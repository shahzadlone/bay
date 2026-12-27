//! Reject duplicate decoded keys before collection can hide an earlier value.
use serde::{
    Deserialize, Deserializer,
    de::{self, MapAccess, Visitor},
};
use std::{collections::BTreeMap, fmt, marker::PhantomData};

pub(crate) fn decode<'de, D, T, const LIMIT: usize>(d: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Fields<T, const N: usize>(PhantomData<T>);
    impl<'de, T, const N: usize> Visitor<'de> for Fields<T, N>
    where
        T: Deserialize<'de>,
    {
        type Value = BTreeMap<String, T>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a bounded record with unique field names")
        }
        fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
        where
            A: MapAccess<'de>,
        {
            let mut fields = BTreeMap::new();
            while let Some(key) = map.next_key::<String>()? {
                if fields.len() >= N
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
    d.deserialize_map(Fields::<T, LIMIT>(PhantomData))
}
