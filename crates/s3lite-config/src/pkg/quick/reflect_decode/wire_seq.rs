use serde::de::{DeserializeSeed, SeqAccess};
use serde_json::Value;
use crate::pkg::quick::reflect_decode::DeErr;
use crate::pkg::quick::reflect_decode::Names;
use crate::pkg::quick::reflect_decode::wire_de::ReflectDe;

pub(super) struct WireSeq<'n> {
    pub(super) it: std::vec::IntoIter<Value>,
    pub(super) names: &'n Names,
}

impl<'de, 'n> SeqAccess<'de> for WireSeq<'n> {
    type Error = DeErr;

    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>, DeErr> {
        match self.it.next() {
            Some(value) => seed.deserialize(ReflectDe { value, names: self.names }).map(Some),
            None => Ok(None),
        }
    }
}
