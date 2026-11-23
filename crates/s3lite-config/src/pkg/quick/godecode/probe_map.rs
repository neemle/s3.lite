use serde::de;
use serde::de::{DeserializeSeed, Deserializer, IntoDeserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use std::cell::RefCell;
use crate::pkg::quick::godecode::de_err::DeErr;
use crate::pkg::quick::godecode::names::Names;
use crate::pkg::quick::godecode::probe::Probe;

pub(super) struct ProbeMap<'a> {
    pub(super) val: &'a RefCell<String>,
    pub(super) names: &'a Names,
    pub(super) key_done: bool,
}

impl<'de, 'a> MapAccess<'de> for ProbeMap<'a> {
    type Error = DeErr;

    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, DeErr> {
        if self.key_done {
            return Err(DeErr("probe".to_string()));
        }
        self.key_done = true;
        seed.deserialize("k".to_string().into_deserializer()).map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, DeErr> {
        let _ = seed.deserialize(Probe { out: self.val, names: self.names });
        Err(DeErr("probe".to_string()))
    }
}
