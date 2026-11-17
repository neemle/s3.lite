//! PORT OF go-src/internal/s3select/json/record.go (208 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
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

/// RawJSON is a byte-slice that contains valid JSON
#[derive(Debug, Clone, Default)]
pub struct RawJSON(pub Vec<u8>);

impl RawJSON {
    /// MarshalJSON instance for []byte that assumes that byte-slice is
    /// already serialized JSON
    pub fn MarshalJSON(&self) -> Result<Vec<u8>> {
        Ok(self.0.clone())
    }
}

/// Record - is JSON record.
#[derive(Debug, Clone)]
pub struct Record {
    // Used in Set(), Marshal*()
    pub KVS: jstream::KVS,

    pub SelectFormat: sql::SelectObjectFormat,
}

impl Default for Record {
    fn default() -> Self {
        Record { KVS: jstream::KVS(Vec::new()), SelectFormat: sql::SelectFmtUnknown }
    }
}

// NOTE(port): sql.Record is an interface; the trait is assumed to also carry `into_any` for the
// `dst.(*Record)` type assertions.
impl sql::Record for Record {
    /// Get - gets the value for a column name.
    fn Get(&self, name: &str) -> Result<Option<Box<sql::Value>>> {
        // Get is implemented directly in the sql package.
        Err(anyhow!("not implemented here"))
    }

    /// Reset the record.
    fn Reset(&mut self) {
        let r = self;
        if !r.KVS.0.is_empty() {
            r.KVS.0.truncate(0);
        }
    }

    /// Clone the record and if possible use the destination provided.
    fn Clone(&self, dst: Option<Box<dyn sql::Record>>) -> Box<dyn sql::Record> {
        let r = self;
        let mut other = reuseRecord(dst);
        if !other.KVS.0.is_empty() {
            other.KVS.0.truncate(0);
        }
        other.KVS.0.extend(r.KVS.0.iter().cloned());
        other
    }

    /// Set - sets the value for a column name.
    fn Set(mut self: Box<Self>, name: &str, value: Box<sql::Value>) -> Result<Box<dyn sql::Record>> {
        let Some(v) = sqlToJSONValue(&value)? else {
            // Go returns r itself.
            return Ok(self);
        };

        let name = name.replace('*', "__ALL__");
        self.KVS.0.push(jstream::KV { Key: name, Value: v });
        Ok(self)
    }

    /// WriteCSV - encodes to CSV data.
    fn WriteCSV(&self, writer: &mut dyn Write, opts: sql::WriteCSVOpts) -> Result<()> {
        let r = self;
        let mut csvRecord: Vec<String> = Vec::new();
        for kv in r.KVS.0.iter() {
            csvRecord.push(csvColumnValue(&kv.Value)?);
        }

        let mut w = csv::NewWriter(writer);
        w.Comma = opts.FieldDelimiter;
        w.Quote = opts.Quote;
        w.AlwaysQuote = opts.AlwaysQuote;
        w.QuoteEscape = opts.QuoteEscape;
        w.Write(&csvRecord)?;
        w.Flush();
        w.Error()
    }

    /// Raw - returns the underlying representation.
    fn Raw(&self) -> (sql::SelectObjectFormat, sql::any) {
        let r = self;
        (r.SelectFormat, Some(Arc::new(r.KVS.clone())))
    }

    /// WriteJSON - encodes to JSON data.
    fn WriteJSON(&self, writer: &mut dyn Write) -> Result<()> {
        let r = self;
        // json.NewEncoder(writer).Encode(r.KVS): KVS has MarshalJSON; Encode appends '\n'.
        let b = r.KVS.MarshalJSON()?;
        writer.write_all(&b)?;
        writer.write_all(b"\n")?;
        Ok(())
    }

    /// Replace the underlying buffer of json data.
    fn Replace(&mut self, k: sql::any) -> Result<()> {
        let r = self;
        match k.as_ref().and_then(|k| k.downcast_ref::<jstream::KVS>()) {
            Some(v) => {
                r.KVS = v.clone();
                Ok(())
            }
            None => Err(anyhow!("cannot replace internal data in json record with type {}", goTypeName(&k))), // %T
        }
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

/// reuseRecord - the record handed back by the caller when it is a json Record, a new one otherwise.
pub fn reuseRecord(dst: Option<Box<dyn sql::Record>>) -> Box<Record> {
    dst.and_then(|dst| dst.into_any().downcast::<Record>().ok()).unwrap_or_default()
}

/// sqlToJSONValue - the JSON value of a sql.Value; None for a missing value (nothing is set then).
fn sqlToJSONValue(value: &sql::Value) -> Result<Option<serde_json::Value>> {
    if let Some(v) = scalarToJSON(value) {
        return Ok(Some(v));
    }
    if value.IsMissing() {
        return Ok(None);
    }
    if let Some(b) = value.ToBytes() {
        return Ok(Some(bytesToJSON(&b)));
    }
    if let Some(arr) = value.ToArray() {
        return Ok(Some(serde_json::Value::Array(arr.iter().map(sqlValueToJSON).collect())));
    }
    Err(anyhow!("unsupported sql value {:?} and type {}", value, value.GetTypeString()))
}

// the JSON value of the scalar sql values (bool, number, timestamp, string, null)
fn scalarToJSON(value: &sql::Value) -> Option<serde_json::Value> {
    if let Some(b) = value.ToBool() {
        return Some(serde_json::Value::Bool(b));
    }
    if let Some(f) = value.ToFloat() {
        return Some(serde_json::Number::from_f64(f).map_or(serde_json::Value::Null, serde_json::Value::Number));
    }
    if let Some(i) = value.ToInt() {
        return Some(serde_json::Value::from(i));
    }
    if let Some(t) = value.ToTimestamp() {
        return Some(serde_json::Value::String(sql::FormatSQLTimestamp(t)));
    }
    if let Some(s) = value.ToString() {
        return Some(serde_json::Value::String(s));
    }
    value.IsNull().then_some(serde_json::Value::Null)
}

// Raw bytes can either be raw json or a CSV value. Only objects and arrays are treated as JSON.
fn bytesToJSON(b: &[u8]) -> serde_json::Value {
    let text = || serde_json::Value::String(String::from_utf8_lossy(b).into_owned());
    if !b.starts_with(b"{") && !b.starts_with(b"[") {
        return text();
    }
    // v = RawJSON(b)
    // TODO(port): RawJSON is kept verbatim in Go; here it is parsed into a serde_json::Value
    serde_json::from_slice::<serde_json::Value>(b).unwrap_or_else(|_| text())
}

/// sqlValueToJSON converts a sql.Value (as found in an array) to the JSON value json.Marshal would produce for it.
fn sqlValueToJSON(v: &sql::Value) -> serde_json::Value {
    match v.MarshalJSON() {
        Ok(b) => serde_json::from_slice::<serde_json::Value>(&b).unwrap_or(serde_json::Value::Null),
        Err(_) => serde_json::Value::Null,
    }
}

/// NewRecord - creates new empty JSON record.
pub fn NewRecord(f: sql::SelectObjectFormat) -> Record {
    Record { KVS: jstream::KVS(Vec::new()), SelectFormat: f }
}

/// csvColumnValue is the type switch of Record.WriteCSV: float64 / int64 / bool / string / nil / []any are written, a
/// nested object (jstream.KVS) is "Cannot marshal unhandled type".
fn csvColumnValue(v: &serde_json::Value) -> Result<String> {
    Ok(match v {
        serde_json::Value::Number(val) => match (val.as_i64(), val.as_u64()) {
            (Some(i), _) => format!("{i}"),
            (None, Some(u)) => format!("{u}"),
            _ => jsonFloat(val.as_f64().unwrap_or(0.0)),
        },
        serde_json::Value::String(val) => val.clone(),
        serde_json::Value::Bool(val) => format!("{val}"),
        serde_json::Value::Null => String::new(),
        serde_json::Value::Array(_) => {
            let mut b = Vec::new();
            jstream::goMarshalValue(v, &mut b)?;
            String::from_utf8_lossy(&b).into_owned()
        }
        serde_json::Value::Object(_) => return Err(anyhow!("Cannot marshal unhandled type: jstream.KVS")),
    })
}

/// jsonFloat converts a float to string similar to Go stdlib formats json floats.
pub fn jsonFloat(f: f64) -> String {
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
        let s = format!("{f:e}");
        let (mant, exp) = s.split_once('e').unwrap();
        let exp: i32 = exp.parse().unwrap();
        if exp < 0 {
            return format!("{}e-{}", mant, -exp);
        }
        return format!("{mant}e+{exp:02}");
    }
    format!("{f}")
}

// goTypeName - fmt's %T of the dynamic value the SQL evaluator hands to Replace
fn goTypeName(k: &sql::any) -> &'static str {
    match k.as_ref() {
        None => "<nil>",
        Some(v) if v.is::<f64>() => "float64",
        Some(v) if v.is::<i64>() => "int64",
        Some(v) if v.is::<String>() => "string",
        Some(v) if v.is::<bool>() => "bool",
        Some(v) if v.is::<Vec<u8>>() => "[]uint8",
        _ => "<unknown>",
    }
}
