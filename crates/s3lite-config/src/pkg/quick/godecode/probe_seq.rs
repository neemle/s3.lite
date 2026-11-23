use serde::de;
use serde::de::{DeserializeSeed, Deserializer, IntoDeserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use std::cell::RefCell;
use crate::pkg::quick::godecode::de_err::DeErr;
use crate::pkg::quick::godecode::names::Names;
use crate::pkg::quick::godecode::probe::Probe;

pub(super) struct ProbeSeq<'a> {
    pub(super) elem: &'a RefCell<String>,
    pub(super) names: &'a Names,
}

impl<'de, 'a> SeqAccess<'de> for ProbeSeq<'a> {
    type Error = DeErr;

    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>, DeErr> {
        let _ = seed.deserialize(Probe { out: self.elem, names: self.names });
        Err(DeErr("probe".to_string()))
    }
}
