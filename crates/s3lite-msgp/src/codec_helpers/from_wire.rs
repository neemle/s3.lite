use crate::append::{append_array_header, append_map_header, append_nil};
use crate::error::ArrayError;
use crate::go::Nilable;
use crate::read::{
    is_nil, read_array_header_bytes, read_map_header_bytes, read_map_key_zc, read_nil_bytes, skip,
    unsafe_string,
};
use anyhow::{Error, Result};
use indexmap::IndexMap;
use s3lite_time::Timestamp;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{BuildHasher, Hash};
use std::sync::Arc;
use crate::codec_helpers::number::Number;

// ---- wire conversions ----

/// Conversion of a decoded wire value into the Rust type of the field (`as` between numbers, `From` otherwise).
pub trait FromWire<Wire> {
    fn from_wire(wire: Wire) -> Self;
}

impl<Wire: Number, T: Number> FromWire<Wire> for T {
    fn from_wire(wire: Wire) -> Self {
        T::narrow(wire.widen())
    }
}

impl<T: From<String>> FromWire<String> for T {
    fn from_wire(wire: String) -> Self {
        T::from(wire)
    }
}

impl<T: From<bool>> FromWire<bool> for T {
    fn from_wire(wire: bool) -> Self {
        T::from(wire)
    }
}

impl<T: From<Vec<u8>>> FromWire<Vec<u8>> for T {
    fn from_wire(wire: Vec<u8>) -> Self {
        T::from(wire)
    }
}

impl<T: From<Timestamp>> FromWire<Timestamp> for T {
    fn from_wire(wire: Timestamp) -> Self {
        T::from(wire)
    }
}

/// A Go `time.Duration` travels as signed nanoseconds; a negative span reads as zero in a `std` duration.
impl FromWire<i64> for std::time::Duration {
    fn from_wire(wire: i64) -> Self {
        std::time::Duration::from_nanos(wire.max(0) as u64)
    }
}
