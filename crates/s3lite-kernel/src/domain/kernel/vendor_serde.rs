//! JSON keys that carry the vendor name.
//!
//! A `serde` rename takes a literal, so a key that follows the vendor name is written by a flattened one-entry map instead:
//! `#[serde(flatten, with = "module")]` on the field, the module made by [`crate::vendor_key!`]. The entry takes the place of the
//! field, so the order of the keys of the document is the order of the fields.
use super::vendor_ident::Ident;
use serde::de::{Deserialize, Deserializer, IgnoredAny, MapAccess, Visitor};
use serde::ser::{Serialize, SerializeMap, Serializer};
use std::fmt;
use std::marker::PhantomData;

/// Writes `value` as the one entry `key: value` of a map.
pub fn serialize<S: Serializer, T: Serialize + ?Sized>(key: &Ident, value: &T, serializer: S) -> Result<S::Ok, S::Error> {
    let mut map = serializer.serialize_map(Some(1))?;
    map.serialize_entry(key.text(), value)?;
    map.end()
}

/// Reads the value of the entry `key` of a map; a map without it gives the default value, every other entry is passed over.
pub fn deserialize<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(key: &Ident, deserializer: D) -> Result<T, D::Error> {
    deserializer.deserialize_map(Entry { key: key.text(), value: PhantomData })
}

struct Entry<'k, T> {
    key: &'k str,
    value: PhantomData<T>,
}

impl<'de, T: Deserialize<'de> + Default> Visitor<'de> for Entry<'_, T> {
    type Value = T;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "a map that may hold {:?}", self.key)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<T, A::Error> {
        let mut found = T::default();
        while let Some(key) = map.next_key::<String>()? {
            if key == self.key {
                found = map.next_value()?;
            } else {
                map.next_value::<IgnoredAny>()?;
            }
        }
        Ok(found)
    }
}

/// A module for `#[serde(flatten, with = "...")]`: `vendor_key!(name, Ident::name("_suffix"))` writes and reads the field under
/// the key the ident derives, which the module also exposes as `name::KEY`.
#[macro_export]
macro_rules! vendor_key {
    ($module:ident, $ident:expr) => {
        pub(crate) mod $module {
            use $crate::domain::kernel::vendor_ident::Ident;

            pub(crate) static KEY: Ident = $ident;

            pub(crate) fn serialize<T: serde::Serialize + ?Sized, S: serde::Serializer>(value: &T, serializer: S) -> Result<S::Ok, S::Error> {
                $crate::domain::kernel::vendor_serde::serialize(&KEY, value, serializer)
            }

            pub(crate) fn deserialize<'de, T: serde::Deserialize<'de> + Default, D: serde::Deserializer<'de>>(deserializer: D) -> Result<T, D::Error> {
                $crate::domain::kernel::vendor_serde::deserialize(&KEY, deserializer)
            }
        }
    };
}
