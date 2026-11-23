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
use crate::codec_helpers::from_wire::FromWire;
use crate::codec_helpers::map_slot::MapSlot;

// ---- encoders ----

/// Appends a msgp array: the item count, then every item through `encode_item`.
pub fn append_array_of<'a, T: 'a>(
    output: Vec<u8>,
    items: impl ExactSizeIterator<Item = &'a T>,
    mut encode_item: impl FnMut(Vec<u8>, &'a T) -> Result<Vec<u8>>,
) -> Result<Vec<u8>> {
    let mut output = append_array_header(output, items.len() as u32);
    for item in items {
        output = encode_item(output, item)?;
    }
    Ok(output)
}

/// Appends a msgp map: the entry count, then key and value of every entry.
pub fn append_map_of<'a, K: 'a, V: 'a>(
    output: Vec<u8>,
    entries: impl ExactSizeIterator<Item = (&'a K, &'a V)>,
    mut encode_key: impl FnMut(Vec<u8>, &'a K) -> Result<Vec<u8>>,
    mut encode_value: impl FnMut(Vec<u8>, &'a V) -> Result<Vec<u8>>,
) -> Result<Vec<u8>> {
    let mut output = append_map_header(output, entries.len() as u32);
    for (key, value) in entries {
        output = encode_key(output, key)?;
        output = encode_value(output, value)?;
    }
    Ok(output)
}

/// Appends a Go `map[K]struct{}`: a map whose values are the empty map.
pub fn append_set_of<'a, K: 'a>(
    output: Vec<u8>,
    keys: impl ExactSizeIterator<Item = &'a K>,
    mut encode_key: impl FnMut(Vec<u8>, &'a K) -> Result<Vec<u8>>,
) -> Result<Vec<u8>> {
    let mut output = append_map_header(output, keys.len() as u32);
    for key in keys {
        output = encode_key(output, key)?;
        output.push(0x80);
    }
    Ok(output)
}

/// Appends the value of a present option through `encode`, or whatever `append_absent` writes for `None`.
pub fn append_option_or<'a, T: 'a>(
    output: Vec<u8>,
    option: Option<&'a T>,
    append_absent: impl FnOnce(Vec<u8>) -> Vec<u8>,
    encode: impl FnOnce(Vec<u8>, &'a T) -> Result<Vec<u8>>,
) -> Result<Vec<u8>> {
    match option {
        Some(value) => encode(output, value),
        None => Ok(append_absent(output)),
    }
}

/// Appends a Go pointer: nil for `None`, else the value through `encode`.
pub fn append_option_of<'a, T: 'a>(
    output: Vec<u8>,
    option: Option<&'a T>,
    encode: impl FnOnce(Vec<u8>, &'a T) -> Result<Vec<u8>>,
) -> Result<Vec<u8>> {
    append_option_or(output, option, append_nil, encode)
}

/// Appends nil when `condition` holds (an `allownil` field that is empty), else whatever `encode` writes.
pub fn append_nil_when(output: Vec<u8>, condition: bool, encode: impl FnOnce(Vec<u8>) -> Result<Vec<u8>>) -> Result<Vec<u8>> {
    if condition { Ok(append_nil(output)) } else { encode(output) }
}

// ---- encoders of types that cannot fail ----
//
// The same containers for item encoders that return the buffer itself: the generated codecs of a type whose encoder
// cannot fail (every encoder of `s3lite-types`) are built from these and have no error path to carry.

/// [`append_array_of`] for an item encoder that cannot fail.
pub fn append_array_with<'a, T: 'a>(
    output: Vec<u8>,
    items: impl ExactSizeIterator<Item = &'a T>,
    mut encode_item: impl FnMut(Vec<u8>, &'a T) -> Vec<u8>,
) -> Vec<u8> {
    let mut output = append_array_header(output, items.len() as u32);
    for item in items {
        output = encode_item(output, item);
    }
    output
}

/// [`append_map_of`] for key and value encoders that cannot fail.
pub fn append_map_with<'a, K: 'a, V: 'a>(
    output: Vec<u8>,
    entries: impl ExactSizeIterator<Item = (&'a K, &'a V)>,
    mut encode_key: impl FnMut(Vec<u8>, &'a K) -> Vec<u8>,
    mut encode_value: impl FnMut(Vec<u8>, &'a V) -> Vec<u8>,
) -> Vec<u8> {
    let mut output = append_map_header(output, entries.len() as u32);
    for (key, value) in entries {
        output = encode_key(output, key);
        output = encode_value(output, value);
    }
    output
}

/// [`append_set_of`] for a key encoder that cannot fail.
pub fn append_set_with<'a, K: 'a>(
    output: Vec<u8>,
    keys: impl ExactSizeIterator<Item = &'a K>,
    mut encode_key: impl FnMut(Vec<u8>, &'a K) -> Vec<u8>,
) -> Vec<u8> {
    let mut output = append_map_header(output, keys.len() as u32);
    for key in keys {
        output = encode_key(output, key);
        output.push(0x80);
    }
    output
}

/// [`append_option_or`] for an encoder that cannot fail.
pub fn append_option_or_with<'a, T: 'a>(
    output: Vec<u8>,
    option: Option<&'a T>,
    append_absent: impl FnOnce(Vec<u8>) -> Vec<u8>,
    encode: impl FnOnce(Vec<u8>, &'a T) -> Vec<u8>,
) -> Vec<u8> {
    match option {
        Some(value) => encode(output, value),
        None => append_absent(output),
    }
}

/// [`append_option_of`] for an encoder that cannot fail.
pub fn append_option_with<'a, T: 'a>(output: Vec<u8>, option: Option<&'a T>, encode: impl FnOnce(Vec<u8>, &'a T) -> Vec<u8>) -> Vec<u8> {
    append_option_or_with(output, option, append_nil, encode)
}

/// [`append_nil_when`] for an encoder that cannot fail.
pub fn append_nil_when_with(output: Vec<u8>, condition: bool, encode: impl FnOnce(Vec<u8>) -> Vec<u8>) -> Vec<u8> {
    if condition { append_nil(output) } else { encode(output) }
}

// ---- decoders ----

/// Reads one value with `read` and stores it, converted to the slot type, in `slot`.
pub fn read_value_into<'a, Wire, T: FromWire<Wire>>(
    bytes: &'a [u8],
    slot: &mut T,
    read: impl FnOnce(&'a [u8]) -> Result<(Wire, &'a [u8])>,
) -> Result<&'a [u8]> {
    let (value, rest) = read(bytes)?;
    *slot = T::from_wire(value);
    Ok(rest)
}

/// Reads one value with `read` and lets `assign` store it in `slot` (a conversion `FromWire` cannot express).
pub fn read_mapped_into<'a, Wire, T>(
    bytes: &'a [u8],
    slot: &mut T,
    read: impl FnOnce(&'a [u8]) -> Result<(Wire, &'a [u8])>,
    assign: impl FnOnce(&mut T, Wire),
) -> Result<&'a [u8]> {
    let (value, rest) = read(bytes)?;
    assign(slot, value);
    Ok(rest)
}

/// Reads a msgp array into a vector (replacing its content), every item through `read_item`.
pub fn read_array_into<'a, T: Default>(
    bytes: &'a [u8],
    slot: &mut Vec<T>,
    mut read_item: impl FnMut(&'a [u8], &mut T) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    let (count, mut rest) = read_array_header_bytes(bytes)?;
    slot.clear();
    for _ in 0..count {
        let mut item = T::default();
        rest = read_item(rest, &mut item)?;
        slot.push(item);
    }
    Ok(rest)
}

/// Reads a msgp array into a fixed size array; any other item count is an error.
pub fn read_fixed_array_into<'a, T>(
    bytes: &'a [u8],
    slot: &mut [T],
    mut read_item: impl FnMut(&'a [u8], &mut T) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    let (count, mut rest) = read_array_header_bytes(bytes)?;
    if count as usize != slot.len() {
        return Err(Error::new(ArrayError { wanted: slot.len() as u32, got: count }));
    }
    for item in slot.iter_mut() {
        rest = read_item(rest, item)?;
    }
    Ok(rest)
}

/// Reads the header of a tuple (`msgp:tuple`) of `count` fields and returns the input behind it.
pub fn read_tuple_header(bytes: &[u8], count: u32) -> Result<&[u8]> {
    let (got, rest) = read_array_header_bytes(bytes)?;
    if got != count {
        return Err(Error::new(ArrayError { wanted: count, got }));
    }
    Ok(rest)
}

/// Reads a msgp map into a map type (replacing its content), keys and values through `read_key` and `read_value`.
pub fn read_map_into<'a, K: Default, V: Default, M: MapSlot<K, V>>(
    bytes: &'a [u8],
    slot: &mut M,
    mut read_key: impl FnMut(&'a [u8], &mut K) -> Result<&'a [u8]>,
    mut read_value: impl FnMut(&'a [u8], &mut V) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    let (count, mut rest) = read_map_header_bytes(bytes)?;
    *slot = M::default();
    for _ in 0..count {
        let (mut key, mut value) = (K::default(), V::default());
        rest = read_key(rest, &mut key)?;
        rest = read_value(rest, &mut value)?;
        slot.put(key, value);
    }
    Ok(rest)
}

/// Reads a msgp map of Go pointers into a map of values: an entry whose value is nil is dropped.
pub fn read_present_map_into<'a, K: Default, V: Default, M: MapSlot<K, V>>(
    bytes: &'a [u8],
    slot: &mut M,
    mut read_key: impl FnMut(&'a [u8], &mut K) -> Result<&'a [u8]>,
    mut read_value: impl FnMut(&'a [u8], &mut V) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    let (count, mut rest) = read_map_header_bytes(bytes)?;
    *slot = M::default();
    for _ in 0..count {
        let mut key = K::default();
        rest = read_key(rest, &mut key)?;
        if is_nil(rest) {
            rest = &rest[1..];
            continue;
        }
        let mut value = V::default();
        rest = read_value(rest, &mut value)?;
        slot.put(key, value);
    }
    Ok(rest)
}
