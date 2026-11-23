use serde::de;
use serde::de::{DeserializeSeed, Deserializer, IntoDeserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use std::cell::RefCell;
use crate::pkg::quick::godecode::de_err::DeErr;
use crate::pkg::quick::godecode::names::Names;
use crate::pkg::quick::godecode::kind_type::container_type;
use crate::pkg::quick::godecode::probe_seq::ProbeSeq;
use crate::pkg::quick::godecode::probe_map::ProbeMap;

/// The recording deserializer: whatever a visitor asks for is written down as a Go type name, and the call fails.
pub(super) struct Probe<'a> {
    pub(super) out: &'a RefCell<String>,
    pub(super) names: &'a Names,
}

impl<'a> Probe<'a> {
fn say<T>(self, ty: &str) -> Result<T, DeErr> {
        *self.out.borrow_mut() = ty.to_string();
        Err(DeErr("probe".to_string()))
    }
}

impl<'de, 'a> Deserializer<'de> for Probe<'a> {
    type Error = DeErr;

    probes! {
        deserialize_any => "interface {}", deserialize_bool => "bool", deserialize_i8 => "int8", deserialize_i16 => "int16",
        deserialize_i32 => "int32", deserialize_i64 => "int", deserialize_u8 => "uint8", deserialize_u16 => "uint16",
        deserialize_u32 => "uint32", deserialize_u64 => "uint64", deserialize_f32 => "float32", deserialize_f64 => "float64",
        deserialize_char => "int32", deserialize_str => "string", deserialize_string => "string", deserialize_bytes => "[]uint8",
        deserialize_byte_buf => "[]uint8", deserialize_unit => "struct {}", deserialize_identifier => "string",
        deserialize_ignored_any => "interface {}",
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        // a pointer / nil-able value is named after what it holds
        let _ = visitor.visit_some(Probe { out: self.out, names: self.names });
        Err(DeErr("probe".to_string()))
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(self, name: &'static str, _visitor: V) -> Result<V::Value, DeErr> {
        let ty = format!("{}.{}", self.names.pkg, name);
        self.say(&ty)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _name: &'static str, visitor: V) -> Result<V::Value, DeErr> {
        let _ = visitor.visit_newtype_struct(Probe { out: self.out, names: self.names });
        Err(DeErr("probe".to_string()))
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        let element = RefCell::new(String::new());
        let _ = visitor.visit_seq(ProbeSeq { elem: &element, names: self.names });
        let inner = element.into_inner();
        self.say(&container_type("[]", &inner))
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, _len: usize, visitor: V) -> Result<V::Value, DeErr> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(self, _name: &'static str, _len: usize, visitor: V) -> Result<V::Value, DeErr> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        let val = RefCell::new(String::new());
        let _ = visitor.visit_map(ProbeMap { val: &val, names: self.names, key_done: false });
        let inner = val.into_inner();
        self.say(&container_type("map[string]", &inner))
    }

    fn deserialize_struct<V: Visitor<'de>>(self, name: &'static str, _fields: &'static [&'static str], _visitor: V) -> Result<V::Value, DeErr> {
        let ty = format!("{}.{}", self.names.pkg, name);
        self.say(&ty)
    }

    fn deserialize_enum<V: Visitor<'de>>(self, _name: &'static str, _variants: &'static [&'static str], _visitor: V) -> Result<V::Value, DeErr> {
        self.say("interface {}")
    }
}
