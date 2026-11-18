//! PORT OF go-src/internal/s3select/sql/record.go (142 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::vendor::simdjson;

// Go `any` (interface{}): None is Go nil, otherwise a shared dynamically typed payload.
// Callers "type switch" with downcast_ref::<T>().
pub type Any = Option<Arc<dyn std::any::Any + Send + Sync>>;

// SelectObjectFormat specifies the format of the underlying data
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SelectObjectFormat(pub i32);

// SelectFmtUnknown - unknown format (default value)
pub(crate) const SELECT_FMT_UNKNOWN: SelectObjectFormat = SelectObjectFormat(0);
// SelectFmtCSV - CSV format
pub(crate) const SELECT_FMT_CSV: SelectObjectFormat = SelectObjectFormat(1);
// SelectFmtJSON - JSON format
pub(crate) const SELECT_FMT_JSON: SelectObjectFormat = SelectObjectFormat(2);
// SelectFmtParquet - Parquet format
pub(crate) const SELECT_FMT_PARQUET: SelectObjectFormat = SelectObjectFormat(4);

// WriteCSVOpts - encapsulates options for Select CSV output
#[derive(Debug, Clone, Default)]
pub struct WriteCSVOpts {
    pub field_delimiter: char,
    pub quote: char,
    pub quote_escape: char,
    pub always_quote: bool,
}

// Record - is a type containing columns and their values.
pub trait Record: std::any::Any + Send {
    // Get returns Ok(None) for Go's (nil, nil).
    fn get_value(&self, name: &str) -> Result<Option<Box<Value>>>;

    // Set a value.
    // Can return a different record type.
    fn set(self: Box<Self>, name: &str, value: Box<Value>) -> Result<Box<dyn Record>>;
    fn write_csv(&self, writer: &mut dyn std::io::Write, options: WriteCSVOpts) -> Result<()>;
    fn write_json(&self, writer: &mut dyn std::io::Write) -> Result<()>;

    // Clone the record and if possible use the destination provided.
    fn duplicate(&self, destination: Option<Box<dyn Record>>) -> Box<dyn Record>;
    fn reset(&mut self);

    // Returns underlying representation
    fn raw(&self) -> (SelectObjectFormat, Any);

    // Replaces the underlying data
    fn replace(&mut self, k: Any) -> Result<()>;

    // Rust-only helper to emulate Go's `dst.(*T)` type assertions.
    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any>;
}

// IterToValue converts a simdjson Iter to its underlying value.
// Objects are returned as simdjson.Object
// Arrays are returned as []interface{} with parsed values.
pub(crate) fn iter_to_value(iter: simdjson::Iter) -> Result<Any> {
    Ok(match iter.type_() {
        simdjson::Type::String => any_payload(iter.string()?),
        simdjson::Type::Float => any_payload(iter.float()?),
        simdjson::Type::Int => any_payload(iter.int()?),
        // Can't fit into int, convert to float.
        simdjson::Type::Uint => match iter.int() {
            Err(_) => any_payload(iter.float()?),
            Ok(value) => any_payload(value),
        },
        simdjson::Type::Bool => any_payload(iter.bool()?),
        simdjson::Type::Object => any_payload(iter.object(None)?),
        simdjson::Type::Array => iter_array_to_value(&iter)?,
        simdjson::Type::Null => None,
        _ => return Err(anyhow!("IterToValue: unknown JSON type: {}", iter.type_().string())),
    })
}

fn any_payload<T: std::any::Any + Send + Sync>(value: T) -> Any {
    Some(Arc::new(value))
}

fn iter_array_to_value(iter: &simdjson::Iter) -> Result<Any> {
    let arr = iter.array(None)?;
    let mut iter = arr.iter();
    let mut destination: Vec<Any> = Vec::new();
    let mut next = simdjson::Iter::default();
    loop {
        let typ = iter.advance_iter(&mut next)?;
        if typ == simdjson::Type::None {
            break;
        }
        let value = iter_to_value(next.clone())?;
        destination.push(value);
    }
    Ok(any_payload(destination))
}

// anyScalarToJSON converts the scalar payloads of AnyToJSON; None when `a` is not a scalar.
fn any_scalar_to_json(any: &(dyn std::any::Any + Send + Sync)) -> Option<serde_json::Value> {
    if let Some(x) = any.downcast_ref::<String>() {
        Some(serde_json::Value::String(x.clone()))
    } else if let Some(x) = any.downcast_ref::<bool>() {
        Some(serde_json::Value::Bool(*x))
    } else if let Some(x) = any.downcast_ref::<i64>() {
        Some(serde_json::Value::from(*x))
    } else if let Some(x) = any.downcast_ref::<u64>() {
        Some(serde_json::Value::from(*x))
    } else {
        any.downcast_ref::<f64>().map(|x| serde_json::Number::from_f64(*x).map_or(serde_json::Value::Null, serde_json::Value::Number))
    }
}

fn any_pairs_to_json(pairs: &[(Any, Any)]) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    for (k, val) in pairs.iter() {
        let key = match any_to_json(k) {
            serde_json::Value::String(text) => text,
            other => other.to_string(),
        };
        map.insert(key, any_to_json(val));
    }
    serde_json::Value::Object(map)
}

// AnyToJSON converts a Go-`any` payload (as produced by IterToValue and the parquet reader) to a serde_json value.
pub(crate) fn any_to_json(value: &Any) -> serde_json::Value {
    let Some(any) = value else { return serde_json::Value::Null };
    if let Some(j) = any_scalar_to_json(&**any) {
        return j;
    }
    if let Some(x) = any.downcast_ref::<Vec<Any>>() {
        return serde_json::Value::Array(x.iter().map(any_to_json).collect());
    }
    if let Some(x) = any.downcast_ref::<Vec<(Any, Any)>>() {
        return any_pairs_to_json(x);
    }
    if let Some(object) = any.downcast_ref::<simdjson::Object>()
        && let Ok(bytes) = object.clone().parse_text(None).and_then(|element| element.marshal_json())
        && let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes)
    {
        return value;
    }
    // sql.Missing{} is an empty struct: json.Marshal writes {}
    if any.downcast_ref::<Missing>().is_some() {
        return serde_json::Value::Object(serde_json::Map::new());
    }
    serde_json::Value::Null
}

// JSONToAny converts a decoded JSON value (jstream KV payload) to a Go-`any` payload: strings, bool, int64/float64
// numbers, Vec<any> arrays and jstream::KVS objects; null is None.
pub(crate) fn json_to_any(value: &serde_json::Value) -> Any {
    match value {
        serde_json::Value::Null => None,
        serde_json::Value::Bool(flag) => Some(Arc::new(*flag)),
        serde_json::Value::String(text) => Some(Arc::new(text.clone())),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Some(Arc::new(i))
            } else {
                Some(Arc::new(n.as_f64().unwrap_or(0.0)))
            }
        }
        serde_json::Value::Array(items) => {
            let items: Vec<Any> = items.iter().map(json_to_any).collect();
            Some(Arc::new(items))
        }
        serde_json::Value::Object(_) => Some(Arc::new(crate::internal::s3select::jstream::kvs_from_value(value))),
    }
}
