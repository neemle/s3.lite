use serde::{Deserialize, Serialize};
use std::borrow::Borrow;
use std::collections::BTreeSet;
use crate::pkg::set::string_set::StringSet;
use crate::pkg::set::string_create::{create_string_set, new_string_set};

/// Reads a string set from one string, `null` or an array of strings.
pub(super) struct StringSetVisitor;

impl<'de> serde::de::Visitor<'de> for StringSetVisitor {
    type Value = StringSet;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a string or an array of strings")
    }
    fn visit_str<E: serde::de::Error>(self, v: &str) -> std::result::Result<StringSet, E> {
        Ok(create_string_set([v]))
    }
    fn visit_string<E: serde::de::Error>(self, v: String) -> std::result::Result<StringSet, E> {
        Ok(create_string_set([v]))
    }
    fn visit_unit<E: serde::de::Error>(self) -> std::result::Result<StringSet, E> {
        Ok(new_string_set())
    }
    fn visit_none<E: serde::de::Error>(self) -> std::result::Result<StringSet, E> {
        Ok(new_string_set())
    }
    fn visit_some<D2: serde::Deserializer<'de>>(self, deserializer: D2) -> std::result::Result<StringSet, D2::Error> {
        deserializer.deserialize_any(StringSetVisitor)
    }
    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> std::result::Result<StringSet, A::Error> {
        let mut set = new_string_set();
        while let Some(entry) = seq.next_element::<String>()? {
            set.add_entry(entry);
        }
        Ok(set)
    }
}
