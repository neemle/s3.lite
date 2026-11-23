use crate::internal::s3select::sql::timestamp_text::{Time, format_sql_timestamp, parse_sql_timestamp};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use crate::internal::s3select::sql::value_contrib::timestamp_compare;
use crate::internal::s3select::sql::errors::err_invalid_data_type;
use crate::internal::s3select::sql::evaluate::FLOAT_CMP_TOLERANCE;
use crate::internal::s3select::sql::value::value::Value;

// The dynamic payload of a Value (Go: `value any`, restricted to the types below).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ValueData {
    Nil,
    Bool(bool),
    String(String),
    Int64(i64),
    Float64(f64),
    Time(Time),
    Bytes(Vec<u8>),
    Array(Vec<Value>),
    Missing,
}
