use anyhow::{Result, anyhow};
use std::io::Read;
use serde_json::Value;
use crate::gob::wire::Schema;
use crate::gob::wire::Val;
use crate::gob::wire::put_result::schema_for;
use crate::gob::wire::Encoder;
use crate::gob::wire::Decoder;

fn zero_json(schema: &Schema) -> Value {
    match schema {
        Schema::Int | Schema::Uint => Value::from(0),
        Schema::Str => Value::String(String::new()),
        Schema::Bytes | Schema::Slice(_) => Value::Array(Vec::new()),
        Schema::Map(..) => Value::Object(Default::default()),
        Schema::Struct(_, f) => Value::Object(f.iter().map(|(_, js, field_schema)| (js.to_string(), zero_json(field_schema))).collect()),
    }
}

fn struct_json(f: &[(&'static str, &'static str, Schema)], values: &[(String, Val)]) -> Value {
    Value::Object(f.iter().map(|(field_name, js, field_schema)| {
        let x = values.iter().find(|(n, _)| n == field_name).map(|(_, x)| from_val(field_schema, x));
        (js.to_string(), x.unwrap_or_else(|| zero_json(field_schema)))
    }).collect())
}

/// from_val converts a decoded gob value into the JSON form of the Rust type `s` describes (absent members are zero).
pub(crate) fn from_val(schema: &Schema, value: &Val) -> Value {
    match (schema, value) {
        (Schema::Int, Val::Int(i)) => Value::from(*i),
        (Schema::Int, Val::Uint(number)) => Value::from(*number as i64),
        (Schema::Uint, Val::Uint(number)) => Value::from(*number),
        (Schema::Uint, Val::Int(i)) => Value::from((*i).max(0) as u64),
        (Schema::Str, Val::Str(x)) => Value::String(x.clone()),
        (Schema::Bytes, Val::Bytes(x)) => Value::Array(x.iter().map(|byte| Value::from(*byte)).collect()),
        (Schema::Slice(element), Val::List(list)) => Value::Array(list.iter().map(|x| from_val(element, x)).collect()),
        (Schema::Map(k, element), Val::Map(map)) => map_json(k, element, map),
        (Schema::Struct(_, f), Val::Struct(values)) => struct_json(f, values),
        _ => zero_json(schema),
    }
}

fn map_json(k: &Schema, element: &Schema, map: &[(Val, Val)]) -> Value {
    Value::Object(map.iter().filter_map(|(key, x)| from_val(k, key).as_str().map(|name| (name.to_string(), from_val(element, x)))).collect())
}

/// encode_value is the gob bytes of `v` when the Rust type is one of the Go types (None otherwise); the JSON form of the
/// value is made only for those.
pub(crate) fn encode_value<T: serde::Serialize + ?Sized>(enc: &mut Encoder, item: &T) -> Option<Result<Vec<u8>>> {
    // (only the thin part is generic)
    encode_json(enc, std::any::type_name::<T>(), &|| serde_json::to_value(item).map_err(|error| anyhow!("gob: encode: {error}")))
}

fn encode_json(enc: &mut Encoder, type_name: &str, json: &dyn Fn() -> Result<Value>) -> Option<Result<Vec<u8>>> {
    let schema = schema_for(type_name)?;
    Some(json().map(|json| enc.encode(&schema, &json)))
}

/// decode_value reads the next gob value as `T` when the Rust type is one of the Go types (None otherwise).
pub(crate) fn decode_value<T: serde::de::DeserializeOwned>(dec: &mut Decoder, reader: &mut dyn Read) -> Option<Result<T>> {
    decode_json(dec, reader, std::any::type_name::<T>()).map(|json| json.and_then(|json| serde_json::from_value(json).map_err(|error| anyhow!("gob: decode: {error}"))))
}

fn decode_json(dec: &mut Decoder, reader: &mut dyn Read, type_name: &str) -> Option<Result<Value>> {
    let schema = schema_for(type_name)?;
    Some(dec.decode(reader).map(|value| from_val(&schema, &value)))
}
