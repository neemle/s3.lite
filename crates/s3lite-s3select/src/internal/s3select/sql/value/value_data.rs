use crate::internal::s3select::sql::timestamp_text::Time;
use crate::internal::s3select::sql::value::Value;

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
