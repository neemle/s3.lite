//! PORT OF go-src/internal/s3select/sql/record.go (142 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::vendor::simdjson;

// Go `any` (interface{}): None is Go nil, otherwise a shared dynamically typed payload.
// Callers "type switch" with downcast_ref::<T>().
pub type any = Option<Arc<dyn std::any::Any + Send + Sync>>;

// SelectObjectFormat specifies the format of the underlying data
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SelectObjectFormat(pub i32);

// SelectFmtUnknown - unknown format (default value)
pub const SelectFmtUnknown: SelectObjectFormat = SelectObjectFormat(0);
// SelectFmtCSV - CSV format
pub const SelectFmtCSV: SelectObjectFormat = SelectObjectFormat(1);
// SelectFmtJSON - JSON format
pub const SelectFmtJSON: SelectObjectFormat = SelectObjectFormat(2);
// SelectFmtSIMDJSON - SIMD JSON format
pub const SelectFmtSIMDJSON: SelectObjectFormat = SelectObjectFormat(3);
// SelectFmtParquet - Parquet format
pub const SelectFmtParquet: SelectObjectFormat = SelectObjectFormat(4);

// WriteCSVOpts - encapsulates options for Select CSV output
#[derive(Debug, Clone, Default)]
pub struct WriteCSVOpts {
    pub FieldDelimiter: char,
    pub Quote: char,
    pub QuoteEscape: char,
    pub AlwaysQuote: bool,
}

// Record - is a type containing columns and their values.
pub trait Record: std::any::Any + Send {
    // Get returns Ok(None) for Go's (nil, nil).
    fn Get(&self, name: &str) -> Result<Option<Box<Value>>>;

    // Set a value.
    // Can return a different record type.
    fn Set(self: Box<Self>, name: &str, value: Box<Value>) -> Result<Box<dyn Record>>;
    fn WriteCSV(&self, writer: &mut dyn std::io::Write, opts: WriteCSVOpts) -> Result<()>;
    fn WriteJSON(&self, writer: &mut dyn std::io::Write) -> Result<()>;

    // Clone the record and if possible use the destination provided.
    fn Clone(&self, dst: Option<Box<dyn Record>>) -> Box<dyn Record>;
    fn Reset(&mut self);

    // Returns underlying representation
    fn Raw(&self) -> (SelectObjectFormat, any);

    // Replaces the underlying data
    fn Replace(&mut self, k: any) -> Result<()>;

    // Rust-only helper to emulate Go's `dst.(*T)` type assertions.
    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any>;
}

// IterToValue converts a simdjson Iter to its underlying value.
// Objects are returned as simdjson.Object
// Arrays are returned as []interface{} with parsed values.
pub fn IterToValue(iter: simdjson::Iter) -> Result<any> {
    Ok(match iter.Type() {
        simdjson::Type::String => anyPayload(iter.String()?),
        simdjson::Type::Float => anyPayload(iter.Float()?),
        simdjson::Type::Int => anyPayload(iter.Int()?),
        // Can't fit into int, convert to float.
        simdjson::Type::Uint => match iter.Int() {
            Err(_) => anyPayload(iter.Float()?),
            Ok(v) => anyPayload(v),
        },
        simdjson::Type::Bool => anyPayload(iter.Bool()?),
        simdjson::Type::Object => anyPayload(iter.Object(None)?),
        simdjson::Type::Array => iterArrayToValue(&iter)?,
        simdjson::Type::Null => None,
        _ => return Err(anyhow!("IterToValue: unknown JSON type: {}", iter.Type().String())),
    })
}

fn anyPayload<T: std::any::Any + Send + Sync>(v: T) -> any {
    Some(Arc::new(v))
}

fn iterArrayToValue(iter: &simdjson::Iter) -> Result<any> {
    let arr = iter.Array(None)?;
    let mut iter = arr.Iter();
    let mut dst: Vec<any> = Vec::new();
    let mut next = simdjson::Iter::default();
    loop {
        let typ = iter.AdvanceIter(&mut next)?;
        if typ == simdjson::Type::None {
            break;
        }
        let v = IterToValue(next.clone())?;
        dst.push(v);
    }
    Ok(anyPayload(dst))
}

// anyScalarToJSON converts the scalar payloads of AnyToJSON; None when `a` is not a scalar.
fn anyScalarToJSON(a: &(dyn std::any::Any + Send + Sync)) -> Option<serde_json::Value> {
    if let Some(x) = a.downcast_ref::<String>() {
        Some(serde_json::Value::String(x.clone()))
    } else if let Some(x) = a.downcast_ref::<bool>() {
        Some(serde_json::Value::Bool(*x))
    } else if let Some(x) = a.downcast_ref::<i64>() {
        Some(serde_json::Value::from(*x))
    } else if let Some(x) = a.downcast_ref::<u64>() {
        Some(serde_json::Value::from(*x))
    } else {
        a.downcast_ref::<f64>().map(|x| serde_json::Number::from_f64(*x).map_or(serde_json::Value::Null, serde_json::Value::Number))
    }
}

fn anyPairsToJSON(pairs: &[(any, any)]) -> serde_json::Value {
    let mut m = serde_json::Map::new();
    for (k, val) in pairs.iter() {
        let key = match AnyToJSON(k) {
            serde_json::Value::String(s) => s,
            other => other.to_string(),
        };
        m.insert(key, AnyToJSON(val));
    }
    serde_json::Value::Object(m)
}

// AnyToJSON converts a Go-`any` payload (as produced by IterToValue and the parquet reader) to a serde_json value.
pub fn AnyToJSON(v: &any) -> serde_json::Value {
    let Some(a) = v else { return serde_json::Value::Null };
    if let Some(j) = anyScalarToJSON(&**a) {
        return j;
    }
    if let Some(x) = a.downcast_ref::<Vec<any>>() {
        return serde_json::Value::Array(x.iter().map(AnyToJSON).collect());
    }
    if let Some(x) = a.downcast_ref::<Vec<(any, any)>>() {
        return anyPairsToJSON(x);
    }
    if let Some(o) = a.downcast_ref::<simdjson::Object>()
        && let Ok(b) = o.clone().Parse(None).and_then(|e| e.MarshalJSON())
        && let Ok(v) = serde_json::from_slice::<serde_json::Value>(&b)
    {
        return v;
    }
    // sql.Missing{} is an empty struct: json.Marshal writes {}
    if a.downcast_ref::<Missing>().is_some() {
        return serde_json::Value::Object(serde_json::Map::new());
    }
    serde_json::Value::Null
}

// JSONToAny converts a decoded JSON value (jstream KV payload) to a Go-`any` payload: strings, bool, int64/float64
// numbers, Vec<any> arrays and jstream::KVS objects; null is None.
pub fn JSONToAny(v: &serde_json::Value) -> any {
    match v {
        serde_json::Value::Null => None,
        serde_json::Value::Bool(b) => Some(Arc::new(*b)),
        serde_json::Value::String(s) => Some(Arc::new(s.clone())),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Some(Arc::new(i))
            } else {
                Some(Arc::new(n.as_f64().unwrap_or(0.0)))
            }
        }
        serde_json::Value::Array(a) => {
            let items: Vec<any> = a.iter().map(JSONToAny).collect();
            Some(Arc::new(items))
        }
        serde_json::Value::Object(_) => Some(Arc::new(crate::internal::s3select::jstream::KVSFromValue(v))),
    }
}
