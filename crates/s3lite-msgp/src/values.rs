//! The reference value semantics that the generated msgp code relies on and that Rust containers do not model: the
//! reference strings that are arbitrary bytes, nil slices and maps, zero times, decoders that must not take the
//! process down.
use crate::error::wrap_error;
use crate::read::{is_nil, read_nil_bytes};
use anyhow::Result;
use indexmap::IndexMap;
use s3lite_time::Timestamp;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// Reports `t.IsZero()`: only year 1 is zero, the unix epoch is a real instant.
pub fn time_is_wire_zero(timestamp: &Timestamp) -> bool {
    timestamp.is_zero()
}

/// Marks an escaped byte in a Rust String that carries the reference string bytes. The reference strings hold any bytes (a
/// msgp 'str' is not validated), a Rust String only UTF-8. [`wire_string_from_bytes`] keeps every byte of an invalid
/// sequence by writing this marker followed by U+F700+byte (U+F780..U+F7FF), and doubles a genuine marker;
/// [`wire_string_to_bytes`] reverses it. The marker is a Unicode noncharacter (U+FDD0), which does not occur in interchanged
/// text, so ordinary strings (valid UTF-8) pass through untouched and the round trip is exact for every byte sequence.
const WIRE_BYTE_ESCAPE: char = '\u{FDD0}';

/// The character U+F700+byte of every byte value (a table, so that no conversion can fail at run time).
const ESCAPED_BYTE: [char; 256] = {
    let mut table = ['\0'; 256];
    let mut byte = 0;
    while byte < 256 {
        table[byte] = match char::from_u32(0xF700 + byte as u32) {
            Some(character) => character,
            None => panic!("U+F700..U+F7FF are characters"),
        };
        byte += 1;
    }
    table
};

fn push_escaped(out: &mut String, text: &str) {
    for character in text.chars() {
        out.push(character);
        if character == WIRE_BYTE_ESCAPE {
            out.push(character);
        }
    }
}

/// Converts the bytes of a string to a Rust String without losing a byte (see `WIRE_BYTE_ESCAPE`).
pub fn wire_string_from_bytes(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes)
        && !text.contains(WIRE_BYTE_ESCAPE)
    {
        return text.to_owned();
    }
    let mut out = String::with_capacity(bytes.len() + 8);
    for chunk in bytes.utf8_chunks() {
        push_escaped(&mut out, chunk.valid());
        for &byte in chunk.invalid() {
            out.push(WIRE_BYTE_ESCAPE);
            out.push(ESCAPED_BYTE[byte as usize]);
        }
    }
    out
}

/// The bytes a string holds for a Rust String made by [`wire_string_from_bytes`] (the identity for every string that
/// has no `WIRE_BYTE_ESCAPE`).
pub fn wire_string_to_bytes(text: &str) -> Cow<'_, [u8]> {
    if !text.contains(WIRE_BYTE_ESCAPE) {
        return Cow::Borrowed(text.as_bytes());
    }
    let mut out: Vec<u8> = Vec::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    let mut buffer = [0u8; 4];
    while let Some(character) = characters.next() {
        if character == WIRE_BYTE_ESCAPE {
            match characters.peek().copied() {
                Some(WIRE_BYTE_ESCAPE) => {
                    characters.next();
                }
                Some(escaped) if (0xF780..=0xF7FF).contains(&(escaped as u32)) => {
                    characters.next();
                    out.push((escaped as u32 - 0xF700) as u8);
                    continue;
                }
                _ => {}
            }
        }
        out.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
    }
    Cow::Owned(out)
}

/// Runs the decode of untrusted bytes (a file read from a drive, a message of a peer) and turns a panic inside it into
/// an error: a damaged input must degrade to a failed load, never take the process down.
pub fn decode_guard<T>(what: &str, decode: impl FnOnce() -> Result<T>) -> Result<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(decode)) {
        Ok(value) => value,
        Err(_) => Err(anyhow::anyhow!("{what}: decoder failed on malformed input")),
    }
}

/// Adds msgp error context (the field path) to a result.
pub fn wrap<T>(result: Result<T>, context: &[&str]) -> Result<T> {
    result.map_err(|error| wrap_error(error, context))
}

/// A slice or map together with its nil-ness. The reference distinguishes a nil slice/map from an empty one on the wire
/// (`allownil` fields write nil, `omitempty` fields skip nil); a bare Vec/HashMap cannot. Default is nil. Mutable access
/// marks the value non-nil (append / insert / assignment in the reference), and `PartialEq` ignores nil-ness like
/// `len()==0`.
#[derive(Clone, Debug)]
pub struct Nilable<T> {
    value: T,
    nil: bool,
}

impl<T: Default> Default for Nilable<T> {
    fn default() -> Self {
        Nilable { value: T::default(), nil: true }
    }
}

impl<T: Default> Nilable<T> {
    /// The `nil` slice/map.
    pub fn nil() -> Self {
        Self::default()
    }

    /// The `make(...)`: an empty value that is not nil.
    pub fn make() -> Self {
        Nilable { value: T::default(), nil: false }
    }
}

impl<T> Nilable<T> {
    /// Wraps a non-nil value.
    pub fn new(value: T) -> Self {
        Nilable { value, nil: false }
    }

    /// Reports `x == nil`.
    pub fn is_nil(&self) -> bool {
        self.nil
    }

    /// Drops the nil-ness.
    pub fn into_inner(self) -> T {
        self.value
    }
}

impl<T> From<T> for Nilable<T> {
    fn from(value: T) -> Self {
        Nilable::new(value)
    }
}

impl<T> std::ops::Deref for Nilable<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> std::ops::DerefMut for Nilable<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.nil = false;
        &mut self.value
    }
}

impl<T: PartialEq> PartialEq for Nilable<T> {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

// Element defaults for the generated decoders: they build a fresh element, key or value of the destination's element
// type without naming it, so generated code needs no imports of the Rust types it touches.

pub fn opt_default<T: Default>(_: &Option<T>) -> T {
    T::default()
}

pub fn opt_box_default<T: Default>(_: &Option<Box<T>>) -> T {
    T::default()
}

pub fn opt_arc_default<T: Default>(_: &Option<Arc<T>>) -> T {
    T::default()
}

pub fn vec_default<T: Default>(_: &Vec<T>) -> T {
    T::default()
}

/// Reads a nillable boxed message: nil clears `slot`, anything else is decoded by `decode` into a fresh value (errors
/// carry `path`). The generated decoders call this instead of spelling out the nil branch per field.
pub fn read_opt_box<'a, T: Default>(
    bytes: &'a [u8],
    slot: &mut Option<Box<T>>,
    path: &[&str],
    decode: impl FnOnce(&mut T, &'a [u8]) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    if is_nil(bytes) {
        *slot = None;
        return read_nil_bytes(bytes);
    }
    let mut value = T::default();
    let rest = wrap(decode(&mut value, bytes), path)?;
    *slot = Some(Box::new(value));
    Ok(rest)
}

/// A default key for maps and sets.
pub trait KeyDefault {
    type K: Default;
    fn key_default(&self) -> Self::K {
        Self::K::default()
    }
}

/// A default value for maps.
pub trait ValDefault {
    type V: Default;
    fn val_default(&self) -> Self::V {
        Self::V::default()
    }
}

impl<K: Default, V: Default, S> KeyDefault for HashMap<K, V, S> {
    type K = K;
}
impl<K: Default, V: Default, S> ValDefault for HashMap<K, V, S> {
    type V = V;
}
impl<K: Default, V: Default> KeyDefault for BTreeMap<K, V> {
    type K = K;
}
impl<K: Default, V: Default> ValDefault for BTreeMap<K, V> {
    type V = V;
}
impl<K: Default, V: Default, S> KeyDefault for IndexMap<K, V, S> {
    type K = K;
}
impl<K: Default, V: Default, S> ValDefault for IndexMap<K, V, S> {
    type V = V;
}
impl<K: Default, S> KeyDefault for HashSet<K, S> {
    type K = K;
}
impl<K: Default> KeyDefault for BTreeSet<K> {
    type K = K;
}
