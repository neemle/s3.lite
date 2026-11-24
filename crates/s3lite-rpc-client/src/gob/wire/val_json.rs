use anyhow::{Result, anyhow};
use std::io::Read;
use serde_json::Value;
use crate::gob::wire::Schema;
use crate::gob::wire::Val;
use crate::gob::wire::put_result::{json_bytes, json_fields, json_list, schema_for};
use crate::gob::wire::Encoder;
use crate::gob::wire::Decoder;

/// to_val converts the JSON form of a Rust value into a gob value of type `s` (null and missing members are zero).
pub(crate) fn to_val(schema: &Schema, value: &Value) -> Result<Val> {
    Ok(match schema {
        Schema::Int => Val::Int(value.as_i64().unwrap_or(0)),
        Schema::Uint => Val::Uint(value.as_u64().unwrap_or(0)),
        Schema::Str => Val::Str(value.as_str().unwrap_or("").to_string()),
        Schema::Bytes => Val::Bytes(json_bytes(value)),
        Schema::Slice(element) => Val::List(json_list(element, value)?),
        Schema::Map(k, element) => Val::Map(map_pairs(k, element, value)?),
        Schema::Struct(_, f) => Val::Struct(json_fields(f, value)?),
    })
}

fn map_pairs(k: &Schema, element: &Schema, value: &Value) -> Result<Vec<(Val, Val)>> {
    let Some(object) = value.as_object() else { return Ok(Vec::new()) };
    object.iter().map(|(key, x)| Ok((to_val(k, &Value::String(key.clone()))?, to_val(element, x)?))).collect()
}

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
    Value::Object(f.iter().map(|(go, js, field_schema)| {
        let x = values.iter().find(|(n, _)| n == go).map(|(_, x)| from_val(field_schema, x));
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
    Value::Object(map.iter().filter_map(|(key, x)| match from_val(k, key) {
        Value::String(name) => Some((name, from_val(element, x))),
        _ => None,
    }).collect())
}

/// encode_value is the gob bytes of `v` when the Rust type is one of the Go types (None otherwise).
pub(crate) fn encode_value<T: serde::Serialize + ?Sized>(enc: &mut Encoder, item: &T) -> Option<Result<Vec<u8>>> {
    // (only the thin part is generic)
    encode_json(enc, std::any::type_name::<T>(), serde_json::to_value(item).map_err(|error| anyhow!("gob: encode: {error}")))
}

fn encode_json(enc: &mut Encoder, type_name: &str, json: Result<Value>) -> Option<Result<Vec<u8>>> {
    let schema = schema_for(type_name)?;
    Some(json.and_then(|json| to_val(&schema, &json)).and_then(|value| enc.encode(&schema, &value)))
}

/// decode_value reads the next gob value as `T` when the Rust type is one of the Go types (None otherwise).
pub(crate) fn decode_value<T: serde::de::DeserializeOwned>(dec: &mut Decoder, reader: &mut dyn Read) -> Option<Result<T>> {
    decode_json(dec, reader, std::any::type_name::<T>()).map(|json| json.and_then(|json| serde_json::from_value(json).map_err(|error| anyhow!("gob: decode: {error}"))))
}

fn decode_json(dec: &mut Decoder, reader: &mut dyn Read, type_name: &str) -> Option<Result<Value>> {
    let schema = schema_for(type_name)?;
    Some(dec.decode(reader).map(|value| from_val(&schema, &value)))
}
