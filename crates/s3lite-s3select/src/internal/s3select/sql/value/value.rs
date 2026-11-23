use crate::internal::s3select::sql::timestamp_text::{Time, format_sql_timestamp, parse_sql_timestamp};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use crate::internal::s3select::sql::value_contrib::timestamp_compare;
use crate::internal::s3select::sql::errors::err_invalid_data_type;
use crate::internal::s3select::sql::evaluate::FLOAT_CMP_TOLERANCE;
use crate::internal::s3select::sql::value::err_float::{csv_array_string, format_float_g, marshal_array_json};
use crate::internal::s3select::sql::value::value_data::ValueData;

// Value represents a value of restricted type reduced from an
// expression represented by an ASTNode. Only one of the fields is
// non-nil.
//
// In cases where we are fetching data from a data source (like csv),
// the type may not be determined yet. In these cases, a byte-slice is
// used.
#[derive(Debug, Clone, PartialEq)]
pub struct Value {
    pub(crate) value: ValueData,
}

impl Value {
// MarshalJSON provides json marshaling of values.
    pub fn marshal_json(&self) -> Result<Vec<u8>> {
        // json.Marshal(v.value)
        match &self.value {
            ValueData::Nil => Ok(b"null".to_vec()),
            ValueData::Bool(flag) => Ok(flag.to_string().into_bytes()),
            ValueData::String(text) => {
                let mut out = Vec::new();
                crate::internal::s3select::jstream::go_marshal_string(text, &mut out);
                Ok(out)
            }
            ValueData::Int64(i) => Ok(i.to_string().into_bytes()),
            // json.Marshal refuses NaN and the infinities
            ValueData::Float64(f) if !f.is_finite() => Err(anyhow!("json: unsupported value: {}", if f.is_nan() { "NaN" } else if *f > 0.0 { "+Inf" } else { "-Inf" })),
            ValueData::Float64(f) => Ok(crate::internal::s3select::json::json_float(*f).into_bytes()),
            ValueData::Time(time) => Ok(serde_json::Value::String(time.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)).to_string().into_bytes()),
            ValueData::Bytes(byte) => Ok(byte.clone()),
            ValueData::Array(items) => marshal_array_json(items),
            ValueData::Missing => Ok(b"{}".to_vec()),
        }
    }

// GetTypeString returns a string representation for vType
    pub(crate) fn get_type_string(&self) -> String {
        match &self.value {
            ValueData::Nil => "NULL".to_string(),
            ValueData::Bool(_) => "BOOL".to_string(),
            ValueData::String(_) => "STRING".to_string(),
            ValueData::Int64(_) => "INT".to_string(),
            ValueData::Float64(_) => "FLOAT".to_string(),
            ValueData::Time(_) => "TIMESTAMP".to_string(),
            ValueData::Bytes(_) => "BYTES".to_string(),
            ValueData::Array(_) => "ARRAY".to_string(),
            ValueData::Missing => "MISSING".to_string(),
        }
    }
}

impl Value {
// ToFloat works for int and float values
    pub(crate) fn to_float(&self) -> Option<f64> {
        match &self.value {
            ValueData::Float64(x) => Some(*x),
            ValueData::Int64(x) => Some(*x as f64),
            _ => None,
        }
    }

// ToInt returns the value if int.
    pub(crate) fn to_int(&self) -> Option<i64> {
        match &self.value {
            ValueData::Int64(x) => Some(*x),
            _ => None,
        }
    }

// ToString returns the value if string.
    pub fn to_string(&self) -> Option<String> {
        match &self.value {
            ValueData::String(x) => Some(x.clone()),
            _ => None,
        }
    }

// Equals returns whether the values strictly match.
    // Both type and value must match.
    pub fn equals(&self, other: &Value) -> bool {
        if !self.same_type_as(other) {
            return false;
        }
        // reflect.DeepEqual(v.value, b.value)
        self.value == other.value
    }

// SameTypeAs return whether the two types are strictly the same.
    pub(crate) fn same_type_as(&self, other: &Value) -> bool {
        std::mem::discriminant(&self.value) == std::mem::discriminant(&other.value)
    }

// ToBool returns the bool value; second return value refers to if the bool
    // conversion succeeded.
    pub(crate) fn to_bool(&self) -> Option<bool> {
        match &self.value {
            ValueData::Bool(x) => Some(*x),
            _ => None,
        }
    }

// ToTimestamp returns the timestamp value if present.
    pub(crate) fn to_timestamp(&self) -> Option<Time> {
        match &self.value {
            ValueData::Time(x) => Some(*x),
            _ => None,
        }
    }

// ToBytes returns the value if byte-slice.
    pub(crate) fn to_bytes(&self) -> Option<Vec<u8>> {
        match &self.value {
            ValueData::Bytes(x) => Some(x.clone()),
            _ => None,
        }
    }

// IsNull - checks if value is missing.
    pub fn is_null(&self) -> bool {
        matches!(self.value, ValueData::Nil)
    }

// IsMissing - checks if value is missing.
    pub(crate) fn is_missing(&self) -> bool {
        matches!(self.value, ValueData::Missing)
    }

pub(crate) fn is_numeric(&self) -> bool {
        matches!(self.value, ValueData::Int64(_) | ValueData::Float64(_))
    }

// setters used internally to mutate values

    pub(crate) fn set_int(&mut self, i: i64) {
        self.value = ValueData::Int64(i);
    }

pub(crate) fn set_float(&mut self, f: f64) {
        self.value = ValueData::Float64(f);
    }

pub(crate) fn set_string(&mut self, text: String) {
        self.value = ValueData::String(text);
    }

pub(crate) fn set_bool(&mut self, flag: bool) {
        self.value = ValueData::Bool(flag);
    }

pub(crate) fn set_timestamp(&mut self, timestamp: Time) {
        self.value = ValueData::Time(timestamp);
    }

// CSVString - convert to string for CSV serialization
    pub(crate) fn csv_string(&self) -> String {
        match &self.value {
            ValueData::Nil | ValueData::Missing => String::new(),
            ValueData::Bool(x) => {
                if *x {
                    return "true".to_string();
                }
                "false".to_string()
            }
            ValueData::String(x) => x.clone(),
            ValueData::Int64(x) => x.to_string(),
            ValueData::Float64(x) => format_float_g(*x),
            ValueData::Time(x) => format_sql_timestamp(*x),
            ValueData::Bytes(x) => String::from_utf8_lossy(x).into_owned(),
            ValueData::Array(x) => csv_array_string(x),
        }
    }

// negate negates a numeric value
    pub(crate) fn negate(&mut self) {
        match &self.value {
            ValueData::Float64(x) => {
                self.value = ValueData::Float64(-*x);
            }
            ValueData::Int64(x) => {
                self.value = ValueData::Int64(x.wrapping_neg());
            }
            _ => {}
        }
    }
}
