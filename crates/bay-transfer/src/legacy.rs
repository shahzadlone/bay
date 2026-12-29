//! The v1 VM wire format. Never project registry authority onto the wire.
mod backup;
pub use backup::{
    VmBackup, VmCapture, VmExport, VmLibrary, VmRollback, stage_handoff, stage_library, stage_vm,
};
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::fmt;
use std::io::{self, Write};
use std::marker::PhantomData;

use serde::de::{SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::ser::{Formatter, Serializer};

use crate::{Error, Inventory, Result, storage, stream::Reader};
use std::{fs::File, os::unix::fs::OpenOptionsExt, path::Path};

const PROJECTS: usize = 256;
const OBJECTS: usize = PROJECTS * 3;

// Enforce the Go list limits while decoding, not after allocating a Vec for
// every tiny item an adversarial one-MiB manifest could contain.
fn list<'de, D, T, const N: usize>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Limited<T, const N: usize>(PhantomData<T>);
    impl<'de, T, const N: usize> Visitor<'de> for Limited<T, N>
    where
        T: Deserialize<'de>,
    {
        type Value = Vec<T>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "an array with at most {N} entries")
        }

        fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
        where
            A: SeqAccess<'de>,
        {
            let mut items = Vec::new();
            while let Some(item) = seq.next_element()? {
                if items.len() == N {
                    return Err(serde::de::Error::invalid_length(N + 1, &self));
                }
                items.push(item);
            }
            Ok(items)
        }
    }
    deserializer.deserialize_seq(Limited::<T, N>(PhantomData))
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Object {
    kind: char,
    bytes: u64,
    sha256: String,
}

// Go writes map keys in lexical order. Using fields also rejects duplicate
// adapters rather than allowing the last value to silently win.
#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Native {
    #[serde(skip_serializing_if = "String::is_empty")]
    omp: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pi: String,
}

impl Native {
    fn empty(&self) -> bool {
        self.omp.is_empty() && self.pi.is_empty()
    }
}

fn zero(v: &u8) -> bool {
    *v == 0
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Project {
    id: String,
    generation: u64,
    image: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    applied: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    wanted: String,
    disk_snapshot: String,
    memory_mib: u32,
    cpus: u8,
    #[serde(default, skip_serializing_if = "zero")]
    disk_gib: u8,
    guest_cwd: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    public_remote: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    enrolled_revision: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    conversation: String,
    entry_kind: String,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "list::<_, _, 128>"
    )]
    entry_argv: Vec<String>,
    #[serde(default, skip_serializing_if = "Native::empty")]
    conversations: Native,
    #[serde(default, skip_serializing_if = "Native::empty")]
    entry_cwds: Native,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u8,
    source_owner: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    destination_owner: String,
    architecture: String,
    snapshot_format: String,
    root_disk_mib: u32,
    restore_network: String,
    #[serde(deserialize_with = "list::<_, _, PROJECTS>")]
    projects: Vec<Project>,
    #[serde(deserialize_with = "list::<_, _, OBJECTS>")]
    objects: Vec<Object>,
}

// encoding/json escapes HTML characters and JavaScript line separators. The
// v1 contract checks the *exact* encoded manifest, including those escapes.
struct GoJson;
impl Formatter for GoJson {
    fn write_string_fragment<W>(&mut self, writer: &mut W, fragment: &str) -> io::Result<()>
    where
        W: Write + ?Sized,
    {
        let mut start = 0;
        for (i, c) in fragment.char_indices() {
            let escaped = match c {
                '<' => b"\\u003c",
                '>' => b"\\u003e",
                '&' => b"\\u0026",
                '\u{2028}' => b"\\u2028",
                '\u{2029}' => b"\\u2029",
                _ => continue,
            };
            writer.write_all(&fragment.as_bytes()[start..i])?;
            writer.write_all(escaped)?;
            start = i + c.len_utf8();
        }
        writer.write_all(&fragment.as_bytes()[start..])
    }
}

fn hex(value: &str, n: usize) -> bool {
    value.len() == n
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

fn slug(id: &str) -> bool {
    id.len() <= 64
        && id.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}

fn native_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_digit() || matches!(b, b'a'..=b'f'),
        })
}

fn cwd(value: &str) -> bool {
    value.len() <= 4096
        && !value.bytes().any(|b| b.is_ascii_control())
        && (value == "/work/repo"
            || value
                .strip_prefix("/work/repo/")
                .is_some_and(|tail| tail.split('/').all(|part| !matches!(part, "" | "." | ".."))))
}

fn public_remote(value: &str) -> bool {
    if value.is_empty() {
        return true;
    }
    let Some((scheme, tail)) = value.split_once("://") else {
        return false;
    };
    let host = tail.split('/').next().unwrap_or_default();
    scheme.eq_ignore_ascii_case("https")
        && !host.is_empty()
        && !host.contains(['@', '\\'])
        && value.len() <= 4096
        && !value.contains(['?', '#'])
        && !value.bytes().any(|b| b.is_ascii_control())
        && value.match_indices('%').all(|(i, _)| {
            value
                .as_bytes()
                .get(i + 1..i + 3)
                .is_some_and(|pair| pair.iter().all(u8::is_ascii_hexdigit))
        })
        && url::Url::parse(value).is_ok_and(|url| {
            url.has_host() && url.username().is_empty() && url.password().is_none()
        })
}

impl Project {
    fn valid(&self) -> bool {
        let kind = self.entry_kind.as_str();
        for (adapter, session, dir) in [
            ("omp", &self.conversations.omp, &self.entry_cwds.omp),
            ("pi", &self.conversations.pi, &self.entry_cwds.pi),
        ] {
            if !session.is_empty()
                && (!native_id(session) || kind == adapter && *session != self.conversation)
                || !dir.is_empty() && (!cwd(dir) || kind == adapter && *dir != self.guest_cwd)
            {
                return false;
            }
        }
        slug(&self.id)
            && self.generation != 0
            && hex(&self.image, 64)
            && hex(&self.disk_snapshot, 64)
            && (self.applied.is_empty() || hex(&self.applied, 64))
            && (self.wanted.is_empty()
                || hex(&self.wanted, 64)
                || self.wanted.strip_prefix('@').is_some_and(slug))
            && (128..=16384).contains(&self.memory_mib)
            && (1..=16).contains(&self.cpus)
            && matches!(self.disk_gib, 0 | 2 | 4 | 8)
            && cwd(&self.guest_cwd)
            && public_remote(&self.public_remote)
            && (self.enrolled_revision.is_empty()
                || hex(&self.enrolled_revision, 40)
                || hex(&self.enrolled_revision, 64))
            && self.conversation.len() <= 256
            && !self.conversation.contains(['\0', '\n', '\r', '/', '\\'])
            && !matches!(self.conversation.as_str(), "." | "..")
            && (!matches!(kind, "omp" | "pi")
                || self.conversation.is_empty()
                || native_id(&self.conversation))
            && matches!(kind, "" | "shell" | "exec" | "none" | "omp" | "pi")
            && self.entry_argv.len() <= 128
            && self
                .entry_argv
                .iter()
                .all(|a| a.len() <= 16 << 10 && !a.contains('\0'))
    }
}

fn go_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "x86" => "386",
        "powerpc64" if cfg!(target_endian = "little") => "ppc64le",
        "powerpc64" => "ppc64",
        "loongarch64" => "loong64",
        arch => arch,
    }
}

impl Manifest {
    fn validate(&self) -> Result<()> {
        let moving = !self.destination_owner.is_empty();
        if self.version != 1
            || self.architecture != go_arch()
            || self.snapshot_format != "microsandbox/0.8.4:file-disk"
            || self.root_disk_mib != 2048
            || self.restore_network != "off"
            || !hex(&self.source_owner, 32)
            || self.projects.is_empty()
            || self.projects.len() > PROJECTS
            || self.objects.len() > OBJECTS
            || moving
                && (self.projects.len() != 1
                    || !hex(&self.destination_owner, 32)
                    || self.source_owner == self.destination_owner)
        {
            return Err(Error::Manifest);
        }
        let mut ids = HashSet::new();
        let mut needed = HashSet::new();
        for p in &self.projects {
            if !p.valid() || !ids.insert(&p.id) {
                return Err(Error::Manifest);
            }
            needed.insert(('I', &p.image));
            needed.insert(('S', &p.disk_snapshot));
            if !p.applied.is_empty() {
                needed.insert(('P', &p.applied));
            }
        }
        // Multiple projects can share a base or have byte-identical snapshots.
        let present: HashSet<_> = self.objects.iter().map(|o| (o.kind, &o.sha256)).collect();
        if present != needed {
            return Err(Error::Inventory);
        }
        Ok(())
    }

    fn encode(&self) -> Result<Vec<u8>> {
        let mut canonical = Vec::new();
        self.serialize(&mut Serializer::with_formatter(&mut canonical, GoJson))?;
        Ok(canonical)
    }
}

pub(crate) fn verify(reader: Reader<'_>) -> Result<Inventory> {
    let (manifest, _) = receive(reader, None)?;
    let moving = !manifest.destination_owner.is_empty();
    Ok(Inventory {
        group: None,
        kind: if moving { "move" } else { "backup" },
        destination_owner: moving.then_some(manifest.destination_owner),
        projects: manifest.projects.into_iter().map(|p| p.id).collect(),
    })
}

fn create(path: &Path) -> Result<File> {
    Ok(File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?)
}

fn check_size(tag: u8, size: u64) -> Result<()> {
    let limit = match tag {
        b'I' => 32_u64 << 30,
        b'S' => 8 << 30,
        b'P' => 8 << 20,
        b'M' => 1 << 20,
        _ => return Err(Error::Manifest),
    };
    if size == 0 || size > limit {
        return Err(Error::StreamLimit);
    }
    Ok(())
}

pub(super) fn extract(reader: Reader<'_>, dir: &Path) -> Result<()> {
    let (manifest, json) = receive(reader, Some(dir))?;
    if !manifest.destination_owner.is_empty() {
        return Err(Error::MoveImport);
    }
    let mut metadata = create(&dir.join("manifest.json"))?;
    metadata.write_all(&json)?;
    metadata.sync_all()?;
    Ok(())
}

fn receive(mut reader: Reader<'_>, stage: Option<&Path>) -> Result<(Manifest, Vec<u8>)> {
    let mut actual = Vec::new();
    loop {
        let [tag] = reader.array()?;
        let size = u64::from_be_bytes(reader.array()?);
        check_size(tag, size)?;
        if tag == b'M' {
            let mut json = vec![0; size as usize];
            reader.read(&mut json)?;
            reader.finish()?;
            let manifest: Manifest = serde_json::from_slice(&json)?;
            if json != manifest.encode()? {
                return Err(Error::Manifest);
            }
            if manifest.objects != actual {
                return Err(Error::Inventory);
            }
            manifest.validate()?;
            return Ok((manifest, json));
        }
        if actual.len() == OBJECTS {
            return Err(Error::StreamLimit);
        }
        let digest = if let Some(dir) = stage {
            storage::check_space(dir, size)?;
            let mut file = create(&dir.join(format!("object-{:03}", actual.len())))?;
            let digest = reader.file(size, &mut file)?;
            file.sync_all()?;
            digest
        } else {
            reader.file(size, &mut io::sink())?
        };
        actual.push(Object {
            kind: tag as char,
            bytes: size,
            sha256: format!("{:x}", sha2::digest::Output::<sha2::Sha256>::from(digest)),
        });
    }
}
