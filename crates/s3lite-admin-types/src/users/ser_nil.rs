use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// Go nil slices marshal as `null` (an allocated empty slice as `[]`); the Rust values cannot tell them apart, so the
// response fields that are nil in practice whenever they are empty serialize as null (and null reads back as empty).
pub(crate) fn ser_vec_nil<T: serde::Serialize, S: serde::Serializer>(value: &Vec<T>, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    if value.is_empty() { serializer.serialize_none() } else { serde::Serialize::serialize(value, serializer) }
}

pub(crate) fn de_vec_nil<'de, T: serde::Deserialize<'de>, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Vec<T>, D::Error> {
    Ok(<Option<Vec<T>> as serde::Deserialize>::deserialize(deserializer)?.unwrap_or_default())
}

pub(crate) fn ser_hmap_nil<V: serde::Serialize, S: serde::Serializer>(value: &HashMap<String, V>, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    if value.is_empty() { serializer.serialize_none() } else { serde::Serialize::serialize(value, serializer) }
}

pub(crate) fn de_hmap_nil<'de, V: serde::Deserialize<'de>, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<HashMap<String, V>, D::Error> {
    Ok(<Option<HashMap<String, V>> as serde::Deserialize>::deserialize(deserializer)?.unwrap_or_default())
}

// Go marshals the zero time.Time as "0001-01-01T00:00:00Z" (omitempty never drops a struct); the port also keeps the unix
// epoch (Default) for an unset time.
pub(crate) fn ser_go_time<S: serde::Serializer>(time: &Timestamp, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    serde::Serialize::serialize(time, serializer)
}

pub(super) fn iam_err_str(error: &Error) -> String {
    error.to_string()
}
