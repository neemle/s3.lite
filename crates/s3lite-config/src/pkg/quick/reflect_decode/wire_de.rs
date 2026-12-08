use serde::de::{Deserializer, Visitor};
use serde_json::Value;
use crate::pkg::quick::reflect_decode::DeErr;
use crate::pkg::quick::reflect_decode::Names;
use crate::pkg::quick::reflect_decode::kind_type::{kind_of, match_field, merge_duplicates, type_err, wanted};
use crate::pkg::quick::reflect_decode::wire_seq::WireSeq;
use crate::pkg::quick::reflect_decode::wire_map::WireMap;

pub(super) struct ReflectDe<'n> {
    pub(super) value: Value,
    pub(super) names: &'n Names,
}

impl<'n> ReflectDe<'n> {
/// The signed integer of the Go type `wire_type` this JSON value is (a null leaves the zero value); the JSON number has to
    /// be an integer within `min..=max`.
    fn wire_signed(&self, wire_type: &str, min: i64, max: i64) -> Result<i64, DeErr> {
        match &self.value {
            Value::Number(number) => match number.as_i64() {
                Some(integer) if (min..=max).contains(&integer) => Ok(integer),
                _ => Err(type_err(&format!("number {}", number), wire_type)),
            },
            Value::Null => Ok(0),
            other => Err(type_err(kind_of(other), wire_type)),
        }
    }

/// The unsigned integer of the Go type `wire_type` this JSON value is: an integer within `0..=max`.
    fn wire_unsigned(&self, wire_type: &str, max: u64) -> Result<u64, DeErr> {
        match &self.value {
            Value::Number(number) => match number.as_u64() {
                Some(integer) if integer <= max => Ok(integer),
                _ => Err(type_err(&format!("number {}", number), wire_type)),
            },
            Value::Null => Ok(0),
            other => Err(type_err(kind_of(other), wire_type)),
        }
    }
}

impl<'de, 'n> Deserializer<'de> for ReflectDe<'n> {
    type Error = DeErr;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        let ReflectDe { value, names } = self;
        match value {
            Value::Null => visitor.visit_unit(),
            Value::Bool(flag) => visitor.visit_bool(flag),
            Value::Number(n) => match (n.as_i64(), n.as_u64()) {
                (Some(i), _) => visitor.visit_i64(i),
                (_, Some(unsigned)) => visitor.visit_u64(unsigned),
                _ => visitor.visit_f64(n.as_f64().unwrap_or(0.0)),
            },
            Value::String(text) => visitor.visit_string(text),
            Value::Array(array) => visitor.visit_seq(WireSeq { it: array.into_iter(), names }),
            Value::Object(object) => visitor.visit_map(WireMap::new(object.into_iter().collect(), names)),
        }
    }

    signed_ints! {
        deserialize_i8 => ("int8", i8), deserialize_i16 => ("int16", i16), deserialize_i32 => ("int32", i32), deserialize_i64 => ("int", i64),
    }

    unsigned_ints! {
        deserialize_u8 => ("uint8", u8), deserialize_u16 => ("uint16", u16), deserialize_u32 => ("uint32", u32), deserialize_u64 => ("uint64", u64),
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        match self.value {
            Value::Bool(flag) => visitor.visit_bool(flag),
            Value::Null => visitor.visit_bool(false),
            other => Err(type_err(kind_of(&other), "bool")),
        }
    }

    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        self.float(visitor, "float32")
    }

    fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        self.float(visitor, "float64")
    }

    fn deserialize_char<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        self.deserialize_string(visitor)
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        self.deserialize_string(visitor)
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        match self.value {
            Value::String(text) => visitor.visit_string(text),
            Value::Null => visitor.visit_string(String::new()),
            other => Err(type_err(kind_of(&other), "string")),
        }
    }

    fn deserialize_bytes<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_byte_buf<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        match &self.value {
            Value::Null => visitor.visit_none(),
            _ => visitor.visit_some(self),
        }
    }

    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        match self.value {
            Value::Null => visitor.visit_unit(),
            other => Err(type_err(kind_of(&other), "struct {}")),
        }
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(self, _name: &'static str, visitor: V) -> Result<V::Value, DeErr> {
        self.deserialize_unit(visitor)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _name: &'static str, visitor: V) -> Result<V::Value, DeErr> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        let ReflectDe { value, names } = self;
        match value {
            Value::Array(array) => visitor.visit_seq(WireSeq { it: array.into_iter(), names }),
            Value::Null => visitor.visit_seq(WireSeq { it: Vec::new().into_iter(), names }),
            other => {
                let want = wanted(names, |path| {
                    let _ = path.deserialize_seq(visitor);
                });
                Err(type_err(kind_of(&other), &want))
            }
        }
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, _len: usize, visitor: V) -> Result<V::Value, DeErr> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(self, _name: &'static str, _len: usize, visitor: V) -> Result<V::Value, DeErr> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        let ReflectDe { value, names } = self;
        match value {
            Value::Object(object) => visitor.visit_map(WireMap::new(object.into_iter().collect(), names)),
            Value::Null => visitor.visit_map(WireMap::new(Vec::new(), names)),
            other => {
                let want = wanted(names, |path| {
                    let _ = path.deserialize_map(visitor);
                });
                Err(type_err(kind_of(&other), &want))
            }
        }
    }

    fn deserialize_struct<V: Visitor<'de>>(self, name: &'static str, fields: &'static [&'static str], visitor: V) -> Result<V::Value, DeErr> {
        let ReflectDe { value, names } = self;
        match value {
            Value::Object(object) => {
                // a null leaves a struct field alone (it keeps its zero value); in a map or a slice it is stored as the zero value
                let entries = object.into_iter().filter(|(_, value)| !value.is_null()).map(|(k, value)| (match_field(fields, k), value)).collect();
                visitor.visit_map(WireMap::new(merge_duplicates(entries), names))
            }
            Value::Null => visitor.visit_map(WireMap::new(Vec::new(), names)),
            other => Err(type_err(kind_of(&other), &names.struct_name(name))),
        }
    }

    fn deserialize_enum<V: Visitor<'de>>(self, name: &'static str, variants: &'static [&'static str], visitor: V) -> Result<V::Value, DeErr> {
        self.value.deserialize_enum(name, variants, visitor).map_err(|error| DeErr(error.to_string()))
    }

    fn deserialize_identifier<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        self.deserialize_string(visitor)
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeErr> {
        visitor.visit_unit()
    }
}

impl<'n> ReflectDe<'n> {
/// The float of the Go type `wire_type` this JSON value is (a null leaves the zero value).
    fn wire_float(&self, wire_type: &str) -> Result<f64, DeErr> {
        match &self.value {
            Value::Number(number) => Ok(number.as_f64().unwrap_or(0.0)),
            Value::Null => Ok(0.0),
            other => Err(type_err(kind_of(other), wire_type)),
        }
    }

fn float<'de, V: Visitor<'de>>(self, visitor: V, wire_type: &str) -> Result<V::Value, DeErr> {
        self.wire_float(wire_type).and_then(|number| visitor.visit_f64(number))
    }
}
