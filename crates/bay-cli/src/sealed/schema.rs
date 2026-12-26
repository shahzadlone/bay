//! A closed, flat JSON record contract, not a general JSON Schema evaluator.
use crate::{Error, Result};
use serde::{
    Deserialize, Deserializer,
    de::{self, MapAccess, Visitor},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    io::{self, Read},
    marker::PhantomData,
};
use zeroize::Zeroizing;

const MAX: usize = 65536;
const FIELDS: usize = 128;

#[derive(PartialEq)]
enum Kind {
    String,
    Integer,
    Boolean,
    Null,
}

impl<'de> Deserialize<'de> for Kind {
    fn deserialize<D>(d: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        match String::deserialize(d)?.as_str() {
            "string" => Ok(Self::String),
            "integer" => Ok(Self::Integer),
            "boolean" => Ok(Self::Boolean),
            "null" => Ok(Self::Null),
            _ => Err(de::Error::custom("unsupported property type")),
        }
    }
}

#[derive(Deserialize)]
#[serde(transparent)]
struct Property(#[serde(deserialize_with = "fields")] BTreeMap<String, Kind>);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Schema {
    #[serde(rename = "type")]
    kind: String,
    #[serde(rename = "additionalProperties")]
    extra: bool,
    #[serde(deserialize_with = "fields")]
    properties: BTreeMap<String, Property>,
    #[serde(default)]
    required: Vec<String>,
}

// Reject duplicate keys, including differently escaped spellings. Otherwise
// the verdict could be about a different value than the consumer sees.
fn fields<'de, D, T>(d: D) -> std::result::Result<BTreeMap<String, T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Fields<T>(PhantomData<T>);
    impl<'de, T> Visitor<'de> for Fields<T>
    where
        T: Deserialize<'de>,
    {
        type Value = BTreeMap<String, T>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a flat record")
        }
        fn visit_map<A>(self, mut map: A) -> std::result::Result<Self::Value, A::Error>
        where
            A: MapAccess<'de>,
        {
            let mut fields = BTreeMap::new();
            while let Some(key) = map.next_key::<String>()? {
                if fields.len() >= FIELDS
                    || key.is_empty()
                    || key.len() > 128
                    || fields.insert(key, map.next_value()?).is_some()
                {
                    return Err(de::Error::custom("unsupported field"));
                }
            }
            Ok(fields)
        }
    }
    d.deserialize_map(Fields(PhantomData))
}

// Keep only the type, not the submitted value. Inspect the JSON token before
// numeric conversion so -0 is an integer but -0.0 and 0e0 are not.
struct Scalar(Kind);
impl<'de> Deserialize<'de> for Scalar {
    fn deserialize<D>(d: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let token = <&serde_json::value::RawValue>::deserialize(d)?.get();
        Ok(Self(match token {
            "true" | "false" => Kind::Boolean,
            "null" => Kind::Null,
            s if s.starts_with('"') && serde_json::from_str::<String>(s).is_ok() => Kind::String,
            s if s.parse::<i64>().is_ok() => Kind::Integer,
            _ => return Err(de::Error::custom("expected a scalar")),
        }))
    }
}

#[derive(Deserialize)]
#[serde(transparent)]
pub(super) struct Fixture(#[serde(deserialize_with = "fields")] BTreeMap<String, Scalar>);

impl Fixture {
    fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > MAX {
            return None;
        }
        serde_json::from_slice(bytes).ok()
    }

    pub(super) fn read() -> Result<(Self, String)> {
        let mut bytes = Zeroizing::new(Vec::with_capacity(MAX + 1));
        io::stdin()
            .lock()
            .take((MAX + 1) as u64)
            .read_to_end(&mut bytes)?;
        let record = Self::parse(&bytes).ok_or_else(|| {
            Error::Refused("expected one flat JSON record on stdin (64 KiB maximum)".into())
        })?;
        use sha2::{Digest, Sha256};
        Ok((record, format!("{:x}", Sha256::digest(&bytes))))
    }

    pub(super) fn matches(&self, mut input: impl Read, length: u64) -> Option<bool> {
        if length > MAX as u64 {
            return None;
        }
        let mut bytes = Zeroizing::new(vec![0; length as usize]);
        input.read_exact(&mut bytes).ok()?;
        if bytes.iter().copied().find(|b| !b.is_ascii_whitespace()) != Some(b'{') {
            return None;
        }
        let rule: Schema = serde_json::from_slice(&bytes).ok()?;
        let mut seen = BTreeSet::new();
        if rule.kind != "object"
            || rule.extra
            || rule
                .properties
                .values()
                .any(|p| p.0.len() != 1 || !p.0.contains_key("type"))
            || rule
                .required
                .iter()
                .any(|field| !rule.properties.contains_key(field) || !seen.insert(field))
        {
            return None;
        }
        Some(
            rule.required.iter().all(|name| self.0.contains_key(name))
                && self.0.iter().all(|(name, value)| {
                    rule.properties
                        .get(name)
                        .is_some_and(|p| p.0["type"] == value.0)
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_ambiguous_records_and_never_ignores_unsupported_rules() {
        for input in [
            r#"{"n":1,"\u006e":2}"#,
            r#"{"n":18446744073709551615}"#,
            r#"{"n":1.0}"#,
            r#"{"n":-0.0}"#,
            r#"{"n":1e0}"#,
            r#"{"n":9223372036854775808}"#,
            r#"{"n":-9223372036854775809}"#,
            r#"{"n":"\ud800"}"#,
            r#"{"n":[]}"#,
            r#"{"n":{}}"#,
            "null",
            "{}{}",
        ] {
            assert!(Fixture::parse(input.as_bytes()).is_none());
        }
        let f = Fixture::parse(br#"{"n":-9}"#).unwrap();
        let rule = r#"{"type":"object","properties":{"n":{"type":"integer"}},"additionalProperties":false,"required":["n"]}"#;
        let evaluate = |s: &str| f.matches(s.as_bytes(), s.len() as u64);
        assert_eq!(evaluate(rule), Some(true));
        for n in ["-0", "0", "-9223372036854775808", "9223372036854775807"] {
            let valid = Fixture::parse(format!(r#"{{"n":{n}}}"#).as_bytes()).unwrap();
            assert_eq!(
                valid.matches(rule.as_bytes(), rule.len() as u64),
                Some(true)
            );
        }
        for kind in ["integer", "null", "boolean", "string"] {
            assert_eq!(
                evaluate(&rule.replace("\"integer\"", &format!(r#"{{"{kind}":null}}"#))),
                None
            );
        }
        assert_eq!(evaluate(&rule.replace("integer", "null")), Some(false));
        for unsupported in [
            rule.replace("false", "true"),
            rule.replace("integer", "number"),
            rule.replace("[\"n\"]", "[\"n\",\"n\"]"),
            rule.replace("[\"n\"]", "[\"other\"]"),
            rule.replace(
                "\"type\":\"integer\"",
                "\"$ref\":\"https://private.invalid\"",
            ),
            rule.replace("\"n\":{", "\"n\":{\"type\":\"null\"},\"n\":{"),
        ] {
            assert_eq!(evaluate(&unsupported), None);
        }
    }
}
