//! Validate OMP line changes without materializing the replacement file or
//! allocating a vector of strings proportional to an expanded blob.
use super::{Error, Result};
use serde::de::{self, Deserialize, Deserializer, SeqAccess, Visitor};
use std::fmt;

#[derive(Clone, Copy, Default)]
pub(super) struct Shape {
    end: u32,
    removed: u32,
    inserted: u32,
}

impl Shape {
    pub(super) fn apply(self, lines: u32) -> Result<u32> {
        if self.end > lines {
            return Err(Error::Attachment);
        }
        (lines - self.removed)
            .checked_add(self.inserted)
            .ok_or(Error::SnapshotLimit)
    }
}

pub(super) enum Delta {
    Inline(Shape),
    Blob(String),
}

struct Line;

impl Visitor<'_> for Line {
    type Value = Line;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("one line")
    }
    fn visit_str<E>(self, text: &str) -> Result<Line, E>
    where
        E: de::Error,
    {
        if text.contains(['\0', '\n']) {
            return Err(E::custom("invalid inserted line"));
        }
        Ok(Line)
    }
}

impl<'de> Deserialize<'de> for Line {
    fn deserialize<D>(de: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        de.deserialize_str(Line)
    }
}

struct Insertions(u32);
struct Count;

impl<'de> Visitor<'de> for Count {
    type Value = Insertions;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("inserted lines")
    }
    fn visit_seq<A>(self, mut seq: A) -> Result<Insertions, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut count = 0;
        while seq.next_element::<Line>()?.is_some() {
            count += 1;
        }
        Ok(Insertions(count))
    }
}

impl<'de> Deserialize<'de> for Insertions {
    fn deserialize<D>(de: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        de.deserialize_seq(Count)
    }
}

struct Regions;
impl<'de> Visitor<'de> for Regions {
    type Value = Delta;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("line changes or a native blob key")
    }
    fn visit_str<E>(self, key: &str) -> Result<Delta, E> {
        Ok(Delta::Blob(key.to_owned()))
    }
    fn visit_seq<A>(self, mut seq: A) -> Result<Delta, A::Error>
    where
        A: SeqAccess<'de>,
    {
        // All coordinates refer to the same original input. A cached shape
        // still has to fit each new input, even for a repeated blob key.
        let mut shape = Shape::default();
        while let Some((start, removed, Insertions(n))) =
            seq.next_element::<(u32, u32, Insertions)>()?
        {
            if start < shape.end || (removed == 0 && n == 0) {
                return Err(de::Error::custom("invalid change range"));
            }
            shape.end = start
                .checked_add(removed)
                .ok_or_else(|| de::Error::custom("range overflow"))?;
            shape.removed += removed;
            shape.inserted += n;
        }
        if shape.inserted == 0 && shape.removed == 0 {
            return Err(de::Error::custom("empty change"));
        }
        Ok(Delta::Inline(shape))
    }
}

impl<'de> Deserialize<'de> for Delta {
    fn deserialize<D>(de: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        de.deserialize_any(Regions)
    }
}
