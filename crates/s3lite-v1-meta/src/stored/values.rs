//! What the server reads out of the values of a body.
use s3lite_msgp as msgp;
use s3lite_stored_model::Entries;

use crate::body::{Field, Value, get};

/// The encoded form of a single value; empty for anything else.
pub(super) fn encoded(value: Option<&Value>) -> &[u8] {
    match value {
        Some(Value::Scalar(found)) => found,
        _ => &[],
    }
}

pub(super) fn scalar<'value>(record: &'value Value, fields: &[Field], name: &str) -> &'value [u8] {
    encoded(get(record, fields, name))
}

pub(super) fn integer(value: &[u8]) -> i64 {
    let found = msgp::read_int_bytes(value);
    found.map(|(value, _)| value).unwrap_or_default()
}

pub(super) fn number(record: &Value, fields: &[Field], name: &str) -> i64 {
    integer(scalar(record, fields, name))
}

pub(super) fn unsigned(record: &Value, fields: &[Field], name: &str) -> u64 {
    let found = msgp::read_uint64_bytes(scalar(record, fields, name));
    found.map(|(value, _)| value).unwrap_or_default()
}

pub(super) fn identifier(record: &Value, fields: &[Field], name: &str) -> [u8; 16] {
    let mut id = [0; 16];
    // an absent identifier is zero
    let _ = msgp::read_exact_bytes(scalar(record, fields, name), &mut id);
    id
}

/// The bytes of a text or binary value.
pub(super) fn payload(value: &Value) -> Vec<u8> {
    let found = encoded(Some(value));
    let read = msgp::read_bytes_zc(found).or_else(|_| msgp::read_map_key_zc(found));
    read.map(|(bytes, _)| bytes.to_vec()).unwrap_or_default()
}

pub(super) fn entries(record: &Value, fields: &[Field], name: &str) -> Entries {
    let found = match get(record, fields, name) {
        Some(Value::Map(found)) => found.as_slice(),
        _ => &[],
    };
    found.iter().map(|(key, value)| (key.clone(), payload(value))).collect()
}

/// The items of an array.
pub(super) fn items<'value>(record: &'value Value, fields: &[Field], name: &str) -> &'value [Value] {
    match get(record, fields, name) {
        Some(Value::Array(found)) => found,
        _ => &[],
    }
}
