//! PORT OF go-src/internal/s3select/json/record.go (208 lines)
#![warn(unused_must_use)]
use crate::prelude::*;

use std::any::Any;
use std::io::Write;

use crate::internal::s3select::jstream;
use crate::internal::s3select::sql;
use crate::vendor::csvparser as csv; // csvparser

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// Record - is JSON record.
#[derive(Debug, Clone)]
pub struct Record {
    // Used in Set(), Marshal*()
    pub kvs: jstream::KVS,

    pub(crate) select_format: sql::SelectObjectFormat,
}

impl Default for Record {
    fn default() -> Self {
        Record { kvs: jstream::KVS(Vec::new()), select_format: sql::SELECT_FMT_UNKNOWN }
    }
}

// NOTE(port): sql.Record is an interface; the trait is assumed to also carry `into_any` for the
// `dst.(*Record)` type assertions.
impl sql::Record for Record {
    /// Get - gets the value for a column name.
    fn get_value(&self, _name: &str) -> Result<Option<Box<sql::Value>>> {
        // Get is implemented directly in the sql package.
        Err(anyhow!("not implemented here"))
    }

    /// Reset the record.
    fn reset(&mut self) {
        let record = self;
        if !record.kvs.0.is_empty() {
            record.kvs.0.truncate(0);
        }
    }

    /// Clone the record and if possible use the destination provided.
    fn duplicate(&self, destination: Option<Box<dyn sql::Record>>) -> Box<dyn sql::Record> {
        let record = self;
        let mut other = reuse_record(destination);
        if !other.kvs.0.is_empty() {
            other.kvs.0.truncate(0);
        }
        other.kvs.0.extend(record.kvs.0.iter().cloned());
        other
    }

    /// Set - sets the value for a column name.
    fn set(mut self: Box<Self>, name: &str, value: Box<sql::Value>) -> Result<Box<dyn sql::Record>> {
        let Some(value) = sql_to_json_value(&value)? else {
            // Go returns r itself.
            return Ok(self);
        };

        let name = name.replace('*', "__ALL__");
        self.kvs.0.push(jstream::KV { key: name, value: value });
        Ok(self)
    }

    /// WriteCSV - encodes to CSV data.
    fn write_csv(&self, writer: &mut dyn Write, options: sql::WriteCSVOpts) -> Result<()> {
        let record = self;
        let mut csv_record: Vec<String> = Vec::new();
        for kv in record.kvs.0.iter() {
            csv_record.push(csv_column_value(&kv.value)?);
        }

        let mut w = csv::new_writer(writer);
        w.comma = options.field_delimiter;
        w.quote = options.quote;
        w.always_quote = options.always_quote;
        w.quote_escape = options.quote_escape;
        w.write_from(&csv_record)?;
        w.flush_pending();
        w.error()
    }

    /// Raw - returns the underlying representation.
    fn raw(&self) -> (sql::SelectObjectFormat, sql::Any) {
        let record = self;
        (record.select_format, Some(Arc::new(record.kvs.clone())))
    }

    /// WriteJSON - encodes to JSON data.
    fn write_json(&self, writer: &mut dyn Write) -> Result<()> {
        let record = self;
        // json.NewEncoder(writer).Encode(r.KVS): KVS has MarshalJSON; Encode appends '\n'.
        let bytes = record.kvs.marshal_json()?;
        writer.write_all(&bytes)?;
        writer.write_all(b"\n")?;
        Ok(())
    }

    /// Replace the underlying buffer of json data.
    fn replace(&mut self, k: sql::Any) -> Result<()> {
        let record = self;
        match k.as_ref().and_then(|k| k.downcast_ref::<jstream::KVS>()) {
            Some(value) => {
                record.kvs = value.clone();
                Ok(())
            }
            None => Err(anyhow!("cannot replace internal data in json record with type {}", go_type_name(&k))), // %T
        }
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

/// reuseRecord - the record handed back by the caller when it is a json Record, a new one otherwise.
pub(crate) fn reuse_record(destination: Option<Box<dyn sql::Record>>) -> Box<Record> {
    destination.and_then(|destination| destination.into_any().downcast::<Record>().ok()).unwrap_or_default()
}

/// sqlToJSONValue - the JSON value of a sql.Value; None for a missing value (nothing is set then).
fn sql_to_json_value(value: &sql::Value) -> Result<Option<serde_json::Value>> {
    if let Some(json) = scalar_to_json(value) {
        return Ok(Some(json));
    }
    if value.is_missing() {
        return Ok(None);
    }
    if let Some(bytes) = value.to_bytes() {
        return Ok(Some(bytes_to_json(&bytes)));
    }
    if let Some(arr) = value.to_array() {
        return Ok(Some(serde_json::Value::Array(arr.iter().map(sql_value_to_json).collect())));
    }
    Err(anyhow!("unsupported sql value {:?} and type {}", value, value.get_type_string()))
}

// the JSON value of the scalar sql values (bool, number, timestamp, string, null)
fn scalar_to_json(value: &sql::Value) -> Option<serde_json::Value> {
    if let Some(flag) = value.to_bool() {
        return Some(serde_json::Value::Bool(flag));
    }
    if let Some(f) = value.to_float() {
        return Some(serde_json::Number::from_f64(f).map_or(serde_json::Value::Null, serde_json::Value::Number));
    }
    if let Some(i) = value.to_int() {
        return Some(serde_json::Value::from(i));
    }
    if let Some(time) = value.to_timestamp() {
        return Some(serde_json::Value::String(sql::format_sql_timestamp(time)));
    }
    if let Some(text) = value.to_string() {
        return Some(serde_json::Value::String(text));
    }
    value.is_null().then_some(serde_json::Value::Null)
}

// Raw bytes can either be raw json or a CSV value. Only objects and arrays are treated as JSON.
fn bytes_to_json(bytes: &[u8]) -> serde_json::Value {
    let text = || serde_json::Value::String(String::from_utf8_lossy(bytes).into_owned());
    if !bytes.starts_with(b"{") && !bytes.starts_with(b"[") {
        return text();
    }
    // v = RawJSON(b)
    // TODO(port): RawJSON is kept verbatim in Go; here it is parsed into a serde_json::Value
    serde_json::from_slice::<serde_json::Value>(bytes).unwrap_or_else(|_| text())
}

/// sqlValueToJSON converts a sql.Value (as found in an array) to the JSON value json.Marshal would produce for it.
fn sql_value_to_json(value: &sql::Value) -> serde_json::Value {
    match value.marshal_json() {
        Ok(bytes) => serde_json::from_slice::<serde_json::Value>(&bytes).unwrap_or(serde_json::Value::Null),
        Err(_) => serde_json::Value::Null,
    }
}

/// NewRecord - creates new empty JSON record.
pub(crate) fn new_record(f: sql::SelectObjectFormat) -> Record {
    Record { kvs: jstream::KVS(Vec::new()), select_format: f }
}

/// csvColumnValue is the type switch of Record.WriteCSV: float64 / int64 / bool / string / nil / []any are written, a
/// nested object (jstream.KVS) is "Cannot marshal unhandled type".
fn csv_column_value(value: &serde_json::Value) -> Result<String> {
    Ok(match value {
        serde_json::Value::Number(val) => match (val.as_i64(), val.as_u64()) {
            (Some(i), _) => format!("{i}"),
            (None, Some(unsigned)) => format!("{unsigned}"),
            _ => json_float(val.as_f64().unwrap_or(0.0)),
        },
        serde_json::Value::String(val) => val.clone(),
        serde_json::Value::Bool(val) => format!("{val}"),
        serde_json::Value::Null => String::new(),
        serde_json::Value::Array(_) => {
            let mut bytes = Vec::new();
            jstream::go_marshal_value(value, &mut bytes)?;
            String::from_utf8_lossy(&bytes).into_owned()
        }
        serde_json::Value::Object(_) => return Err(anyhow!("Cannot marshal unhandled type: jstream.KVS")),
    })
}

/// jsonFloat converts a float to string similar to Go stdlib formats json floats.
pub(crate) fn json_float(f: f64) -> String {
    // Convert as if by ES6 number to string conversion.
    // This matches most other JSON generators.
    // See golang.org/issue/6384 and golang.org/issue/14135.
    // Like fmt %g, but the exponent cutoffs are different
    // and exponents themselves are not padded to two digits.
    let abs = f.abs();
    let mut fmt = b'f';
    if abs != 0.0
        && (abs < 1e-6 || abs >= 1e21) {
            fmt = b'e';
        }
    // strconv.AppendFloat(dst, f, fmt, -1, 64)
    if f.is_nan() {
        return "NaN".to_string();
    }
    if f.is_infinite() {
        return if f > 0.0 { "+Inf".to_string() } else { "-Inf".to_string() };
    }
    if fmt == b'e' {
        // Rust gives "1.5e-7" / "1e21"; Go gives "1.5e-07" / "1e+21" which jsonFloat then
        // cleans up from e-07 to e-7.
        let text = format!("{f:e}");
        let (mant, exp) = text.split_once('e').unwrap();
        let exp: i32 = exp.parse().unwrap();
        if exp < 0 {
            return format!("{}e-{}", mant, -exp);
        }
        return format!("{mant}e+{exp:02}");
    }
    format!("{f}")
}

// goTypeName - fmt's %T of the dynamic value the SQL evaluator hands to Replace
fn go_type_name(k: &sql::Any) -> &'static str {
    match k.as_ref() {
        None => "<nil>",
        Some(value) if value.is::<f64>() => "float64",
        Some(value) if value.is::<i64>() => "int64",
        Some(value) if value.is::<String>() => "string",
        Some(value) if value.is::<bool>() => "bool",
        Some(value) if value.is::<Vec<u8>>() => "[]uint8",
        _ => "<unknown>",
    }
}
