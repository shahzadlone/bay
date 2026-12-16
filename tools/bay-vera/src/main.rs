//! One private, host-initiated check per process. Only the controller constructs
//! stdin under its live policy locks. `actor` is the authenticated receiver;
//! `audience` and `digest` identify the reviewed note. `grant` must come from
//! the current, reciprocal operator approvals, never a peer or replica. Pass
//! null on revocation. Send one JSON object (≤1024 bytes) then close stdin:
//! `status.v1` uses the same schema in a distinct resource namespace.
//! `{"type":"note.v1","permission":"read","actor":UUID,"audience":UUID,
//! "digest":SHA256,"grant":{"audience":UUID,"digest":SHA256}}`.
//! UUIDs are canonical v4 strings; digests are lowercase hex strings. Only a
//! successful exit and exactly `allow\n` can confirm an already positive host
//! decision. Treat `deny\n`, malformed responses and all errors as refusals.

use std::io::{self, Read};
use std::process::ExitCode;

use serde::{Deserialize, Deserializer, de::Error as _};
use serde_json::value::RawValue;

mod policy;

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("could not obtain ephemeral randomness: {0}")]
    Random(#[from] getrandom::Error),
    #[error("could not encode principal: {0}")]
    Principal(#[from] vera_crypto::jwt::JwtError),
    #[error("invalid principal identity: {0}")]
    Identity(#[from] vera_identity::Error),
    #[error("Vera policy evaluation failed: {0}")]
    Policy(#[from] vera_modules::acp::error::AcpError),
}

type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Note<'a> {
    audience: &'a str,
    digest: &'a str,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    permission: &'a str,
    actor: &'a str,
    audience: &'a str,
    digest: &'a str,
    #[serde(default, borrow, deserialize_with = "grant")]
    grant: Option<Note<'a>>,
}

// Serde's derived struct decoders also accept positional arrays. Only named
// fields may carry host authority, even if an array has the right length.
fn object<'a, T>(input: &'a [u8]) -> Option<T>
where
    T: Deserialize<'a>,
{
    if input.trim_ascii_start().first() != Some(&b'{') {
        return None;
    }
    serde_json::from_slice(input).ok()
}

fn grant<'de, D>(input: D) -> Result<Option<Note<'de>>, D::Error>
where
    D: Deserializer<'de>,
{
    Option::<&RawValue>::deserialize(input)?
        .map(|raw| object(raw.get().as_bytes()).ok_or_else(|| D::Error::custom("invalid grant")))
        .transpose()
}

fn main() -> ExitCode {
    const MAX_REQUEST: usize = 1024;
    let mut request = Vec::with_capacity(MAX_REQUEST + 1);
    if std::env::args_os().len() != 1
        || io::stdin()
            .take(MAX_REQUEST as u64 + 1)
            .read_to_end(&mut request)
            .is_err()
        || request.len() > MAX_REQUEST
    {
        return ExitCode::FAILURE;
    }
    let Some(check) = object(&request) else {
        return ExitCode::FAILURE;
    };
    match policy::evaluate(check) {
        Ok(true) => println!("allow"),
        Ok(false) => println!("deny"),
        Err(_) => return ExitCode::FAILURE,
    }
    ExitCode::SUCCESS
}
