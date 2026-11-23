use serde::de;
use serde::de::{DeserializeSeed, Deserializer, IntoDeserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use std::cell::RefCell;
use crate::pkg::quick::godecode::de_err::DeErr;
use crate::pkg::quick::godecode::names::Names;
use crate::pkg::quick::godecode::go_de::GoDe;

pub(super) struct GoSeq<'n> {
    pub(super) it: std::vec::IntoIter<Value>,
    pub(super) names: &'n Names,
}

impl<'de, 'n> SeqAccess<'de> for GoSeq<'n> {
    type Error = DeErr;

    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>, DeErr> {
        match self.it.next() {
            Some(value) => seed.deserialize(GoDe { value, names: self.names }).map(Some),
            None => Ok(None),
        }
    }
}
