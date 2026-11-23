use serde::de;
use serde::de::{DeserializeSeed, Deserializer, IntoDeserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use std::cell::RefCell;
use crate::pkg::quick::godecode::de_err::DeErr;
use crate::pkg::quick::godecode::names::Names;
use crate::pkg::quick::godecode::go_de::GoDe;

pub(super) struct GoMap<'n> {
    pub(super) it: std::vec::IntoIter<(String, Value)>,
    pub(super) pending: Option<Value>,
    pub(super) names: &'n Names,
}

impl<'n> GoMap<'n> {
pub(super) fn new(entries: Vec<(String, Value)>, names: &'n Names) -> GoMap<'n> {
        GoMap { it: entries.into_iter(), pending: None, names }
    }
}

impl<'de, 'n> MapAccess<'de> for GoMap<'n> {
    type Error = DeErr;

    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, DeErr> {
        match self.it.next() {
            Some((k, value)) => {
                self.pending = Some(value);
                seed.deserialize(k.into_deserializer()).map(Some)
            }
            None => Ok(None),
        }
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, DeErr> {
        let pending = self.pending.take().unwrap_or(Value::Null);
        seed.deserialize(GoDe { value: pending, names: self.names })
    }
}
