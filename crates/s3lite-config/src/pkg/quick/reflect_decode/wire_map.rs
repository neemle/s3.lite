use serde::de::{DeserializeSeed, IntoDeserializer, MapAccess};
use serde_json::Value;
use crate::pkg::quick::reflect_decode::DeErr;
use crate::pkg::quick::reflect_decode::Names;
use crate::pkg::quick::reflect_decode::wire_de::ReflectDe;

pub(super) struct WireMap<'n> {
    pub(super) it: std::vec::IntoIter<(String, Value)>,
    pub(super) pending: Option<Value>,
    pub(super) names: &'n Names,
}

impl<'n> WireMap<'n> {
pub(super) fn new(entries: Vec<(String, Value)>, names: &'n Names) -> WireMap<'n> {
        WireMap { it: entries.into_iter(), pending: None, names }
    }
}

impl<'de, 'n> MapAccess<'de> for WireMap<'n> {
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
        seed.deserialize(ReflectDe { value: pending, names: self.names })
    }
}
