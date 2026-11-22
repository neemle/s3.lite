//! Combinators the generated codecs (`*_gen.rs`, emitted by `scripts/msgp_gen.py`) are built from.
//!
//! A generated field codec is one expression: the container shapes (arrays, maps, sets, options) and the wire
//! conversions of the leaf types live here, so a generated function stays a few lines long whatever the type.
//! Encoders take the output buffer and return it (`FnMut(Vec<u8>, &T) -> Result<Vec<u8>>`), decoders take the input
//! and the slot to fill and return the remaining input (`FnMut(&[u8], &mut T) -> Result<&[u8]>`), like the primitives.
use crate::append::{append_array_header, append_map_header, append_nil};
use crate::error::ArrayError;
use crate::go::Nilable;
use crate::read::{is_nil, read_array_header_bytes, read_map_header_bytes, read_map_key_zc, read_nil_bytes, skip, unsafe_string};
use anyhow::{Error, Result};
use indexmap::IndexMap;
use s3lite_time::Timestamp;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{BuildHasher, Hash};
use std::sync::Arc;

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

// ---- wire conversions ----

/// Conversion of a decoded wire value into the Rust type of the field (`as` between numbers, `From` otherwise).
pub trait FromWire<Wire> {
    fn from_wire(wire: Wire) -> Self;
}

/// A number in its widest form: an integer or a float.
#[derive(Clone, Copy)]
pub enum Wide {
    Int(i128),
    Float(f64),
}

/// A primitive number a wire reader produces or a Rust field holds; the conversion between two of them is `as`.
pub trait Number: Copy {
    fn widen(self) -> Wide;
    fn narrow(wide: Wide) -> Self;
}

macro_rules! number {
    ($variant:ident, $wide:ty; $($primitive:ty),*) => {
        $(impl Number for $primitive {
            fn widen(self) -> Wide {
                Wide::$variant(self as $wide)
            }

            fn narrow(wide: Wide) -> Self {
                match wide {
                    Wide::Int(value) => value as $primitive,
                    Wide::Float(value) => value as $primitive,
                }
            }
        })*
    };
}

number!(Int, i128; i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);
number!(Float, f64; f32, f64);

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

/// A map type a generated decoder can fill entry by entry.
pub trait MapSlot<K, V>: Default {
    fn put(&mut self, key: K, value: V);
}

impl<K: Eq + Hash, V, S: BuildHasher + Default> MapSlot<K, V> for HashMap<K, V, S> {
    fn put(&mut self, key: K, value: V) {
        self.insert(key, value);
    }
}

impl<K: Ord, V> MapSlot<K, V> for BTreeMap<K, V> {
    fn put(&mut self, key: K, value: V) {
        self.insert(key, value);
    }
}

impl<K: Eq + Hash, V, S: BuildHasher + Default> MapSlot<K, V> for IndexMap<K, V, S> {
    fn put(&mut self, key: K, value: V) {
        self.insert(key, value);
    }
}

/// A set type a generated decoder can fill key by key.
pub trait SetSlot<K>: Default {
    fn put(&mut self, key: K);
}

impl<K: Eq + Hash, S: BuildHasher + Default> SetSlot<K> for HashSet<K, S> {
    fn put(&mut self, key: K) {
        self.insert(key);
    }
}

impl<K: Ord> SetSlot<K> for BTreeSet<K> {
    fn put(&mut self, key: K) {
        self.insert(key);
    }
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

/// Reads a Go `map[K]struct{}` into a set type (replacing its content); the empty values are skipped.
pub fn read_set_into<'a, K: Default, S: SetSlot<K>>(
    bytes: &'a [u8],
    slot: &mut S,
    mut read_key: impl FnMut(&'a [u8], &mut K) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    let (count, mut rest) = read_map_header_bytes(bytes)?;
    *slot = S::default();
    for _ in 0..count {
        let mut key = K::default();
        rest = read_key(rest, &mut key)?;
        rest = skip(rest)?;
        slot.put(key);
    }
    Ok(rest)
}

fn read_wrapped_option<'a, T: Default, Holder>(
    bytes: &'a [u8],
    slot: &mut Option<Holder>,
    wrap_value: impl FnOnce(T) -> Holder,
    read: impl FnOnce(&'a [u8], &mut T) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    if is_nil(bytes) {
        *slot = None;
        return read_nil_bytes(bytes);
    }
    let mut value = T::default();
    let rest = read(bytes, &mut value)?;
    *slot = Some(wrap_value(value));
    Ok(rest)
}

/// Reads a Go pointer into an option: nil clears it, anything else is read into a fresh value by `read`.
pub fn read_option_into<'a, T: Default>(
    bytes: &'a [u8],
    slot: &mut Option<T>,
    read: impl FnOnce(&'a [u8], &mut T) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    read_wrapped_option(bytes, slot, |value| value, read)
}

/// Like [`read_option_into`] for an option of a box.
pub fn read_boxed_option_into<'a, T: Default>(
    bytes: &'a [u8],
    slot: &mut Option<Box<T>>,
    read: impl FnOnce(&'a [u8], &mut T) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    read_wrapped_option(bytes, slot, Box::new, read)
}

/// Like [`read_option_into`] for an option of an `Arc`.
pub fn read_shared_option_into<'a, T: Default>(
    bytes: &'a [u8],
    slot: &mut Option<Arc<T>>,
    read: impl FnOnce(&'a [u8], &mut T) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    read_wrapped_option(bytes, slot, Arc::new, read)
}

/// Reads a value that is always present on the wire into an option field: the option is `Some` afterwards.
pub fn read_some_into<'a, T: Default>(
    bytes: &'a [u8],
    slot: &mut Option<T>,
    read: impl FnOnce(&'a [u8], &mut T) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    let mut value = T::default();
    let rest = read(bytes, &mut value)?;
    *slot = Some(value);
    Ok(rest)
}

/// Reads a Go pointer into a box (the pointer is never nil on this side).
pub fn read_box_into<'a, T: Default>(
    bytes: &'a [u8],
    slot: &mut Box<T>,
    read: impl FnOnce(&'a [u8], &mut T) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    let mut value = T::default();
    let rest = read(bytes, &mut value)?;
    *slot = Box::new(value);
    Ok(rest)
}

/// Reads an `allownil` Go slice or map into a [`Nilable`]: nil reads as nil, anything else as a present value.
pub fn read_nilable_into<'a, T: Default>(
    bytes: &'a [u8],
    slot: &mut Nilable<T>,
    read: impl FnOnce(&'a [u8], &mut T) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    if is_nil(bytes) {
        *slot = Nilable::nil();
        return read_nil_bytes(bytes);
    }
    let mut value = T::default();
    let rest = read(bytes, &mut value)?;
    *slot = Nilable::new(value);
    Ok(rest)
}

/// Reads an `allownil` field: nil resets the slot to its default, anything else is read by `read`.
pub fn read_default_on_nil_into<'a, T: Default>(
    bytes: &'a [u8],
    slot: &mut T,
    read: impl FnOnce(&'a [u8], &mut T) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    if is_nil(bytes) {
        *slot = T::default();
        return read_nil_bytes(bytes);
    }
    read(bytes, slot)
}

// ---- messages decoded field by field ----

/// Decoder of one field of a message of type `T`: reads the field value into `target` and returns the rest.
pub(crate) type FieldFn<T> = for<'a> fn(&mut T, &'a [u8]) -> Result<&'a [u8]>;

/// One entry of the field table of a generated map codec: the wire name, the bit that marks an `omitempty` field as seen
/// (0 for a field no clearing needs), and the decoder of the field.
pub struct FieldDecoder<T> {
    pub name: &'static str,
    pub bit: u32,
    pub decode: FieldFn<T>,
}

/// Reads a msgp map into `target` through the field table; a key the table does not know is skipped.
pub fn read_map_fields<'a, T>(target: &mut T, bytes: &'a [u8], fields: &[FieldDecoder<T>]) -> Result<&'a [u8]> {
    Ok(read_map_fields_masked(target, bytes, fields)?.0)
}

/// Like [`read_map_fields`], and also returns the mask of the `omitempty` fields that were present.
pub fn read_map_fields_masked<'a, T>(target: &mut T, bytes: &'a [u8], fields: &[FieldDecoder<T>]) -> Result<(&'a [u8], u32)> {
    let (count, mut rest) = read_map_header_bytes(bytes)?;
    let mut seen = 0;
    for _ in 0..count {
        let (key, after_key) = read_map_key_zc(rest)?;
        let name = unsafe_string(key);
        rest = match fields.iter().find(|entry| entry.name == name) {
            Some(entry) => {
                seen |= entry.bit;
                (entry.decode)(target, after_key)?
            }
            None => skip(after_key)?,
        };
    }
    Ok((rest, seen))
}

/// Resets an `omitempty` field to its default when the map did not carry it (`msgp:clearomitted`).
pub fn clear_unless_seen<T: Default>(seen: u32, bit: u32, slot: &mut T) {
    if seen & bit == 0 {
        *slot = T::default();
    }
}
