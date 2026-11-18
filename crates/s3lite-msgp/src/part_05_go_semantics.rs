// Go value semantics that the generated msgp code relies on and that Rust containers do not model.
// Not part of tinylib/msgp itself: helpers shared by the 1:1 ports of the *_gen.go bodies.
use s3lite_time::Timestamp;
use super::*;
use anyhow::Result;
use indexmap::IndexMap;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// goZeroTime returns Go's `time.Time{}` (year 1), the value msgp writes for an unset time.Time.
pub fn go_zero_time() -> Timestamp {
    Timestamp::zero()
}

/// timeIsGoZero reports `t.IsZero()`: only year 1 is zero, the unix epoch is a real instant.
pub fn time_is_go_zero(timestamp: &Timestamp) -> bool {
    timestamp.is_go_zero()
}

/// AppendGoTime is AppendTime for a Go `time.Time` field. `Time::default()` is Go's zero time, so the
/// encoding (12 byte ext, sec = -62135596800) is what Go writes for `time.Time{}`.
pub fn append_go_time(bytes: Vec<u8>, timestamp: Timestamp) -> Vec<u8> {
    append_time(bytes, timestamp)
}

/// ReadGoTimeBytes is ReadTimeBytes for a Go `time.Time` field (kept for the generated code).
pub fn read_go_time_bytes(bytes: &[u8]) -> Result<(Timestamp, &[u8])> {
    read_time_bytes(bytes)
}

/// IsNil reports whether the next object in b is a msgpack nil.
pub fn is_nil(bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes[0] == 0xc0
}

/// GoByteEscape marks an escaped byte in a Rust String that carries Go string bytes. Go strings hold any
/// bytes (a msgp 'str' is not validated), a Rust String only UTF-8. GoStringFromBytes keeps every byte of an
/// invalid sequence by writing GoByteEscape followed by U+F700+byte (U+F780..U+F7FF), and doubles a genuine
/// GoByteEscape; GoStringToBytes reverses it. The marker is a Unicode noncharacter (U+FDD0), which does not
/// occur in interchanged text, so ordinary strings (valid UTF-8) pass through untouched and the round trip
/// is exact for every byte sequence.
pub(crate) const GO_BYTE_ESCAPE: char = '\u{FDD0}';

fn go_push_escaped(out: &mut String, text: &str) {
    if !text.contains(GO_BYTE_ESCAPE) {
        out.push_str(text);
        return;
    }
    for character in text.chars() {
        out.push(character);
        if character == GO_BYTE_ESCAPE {
            out.push(character);
        }
    }
}

/// GoStringFromBytes converts the bytes of a Go string to a Rust String without losing a byte
/// (see GoByteEscape).
pub fn go_string_from_bytes(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes)
        && !text.contains(GO_BYTE_ESCAPE) {
            return text.to_owned();
        }
    let mut out = String::with_capacity(bytes.len() + 8);
    let mut rest = bytes;
    while !rest.is_empty() {
        match std::str::from_utf8(rest) {
            Ok(text) => {
                go_push_escaped(&mut out, text);
                break;
            }
            Err(error) => {
                let (valid, after) = rest.split_at(error.valid_up_to());
                if let Ok(text) = std::str::from_utf8(valid) {
                    go_push_escaped(&mut out, text);
                }
                // error_len() is None for a sequence cut off by the end of the input: all of it is invalid.
                let n = error.error_len().unwrap_or(after.len()).max(1);
                for &byte in &after[..n] {
                    out.push(GO_BYTE_ESCAPE);
                    out.push(char::from_u32(0xF700 + byte as u32).unwrap_or('\u{FFFD}'));
                }
                rest = &after[n..];
            }
        }
    }
    out
}

/// GoStringToBytes returns the bytes a Go string holds for a Rust String made by GoStringFromBytes
/// (the identity for every string that has no GoByteEscape).
pub fn go_string_to_bytes(text: &str) -> std::borrow::Cow<'_, [u8]> {
    if !text.contains(GO_BYTE_ESCAPE) {
        return std::borrow::Cow::Borrowed(text.as_bytes());
    }
    let mut out: Vec<u8> = Vec::with_capacity(text.len());
    let mut it = text.chars().peekable();
    let mut buffer = [0u8; 4];
    while let Some(character) = it.next() {
        if character != GO_BYTE_ESCAPE {
            out.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
            continue;
        }
        match it.peek().copied() {
            Some(n) if n == GO_BYTE_ESCAPE => {
                it.next();
                out.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
            }
            Some(n) if (0xF780..=0xF7FF).contains(&(n as u32)) => {
                it.next();
                out.push((n as u32 - 0xF700) as u8);
            }
            _ => out.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes()),
        }
    }
    std::borrow::Cow::Owned(out)
}

/// ReadStringBytesRaw reads a 'str' object without a UTF-8 check (Go strings are arbitrary bytes).
pub fn read_string_bytes_raw(bytes: &[u8]) -> Result<(Vec<u8>, &[u8])> {
    let (value, rest) = read_string_zc(bytes)?;
    Ok((value.to_vec(), rest))
}

/// DecodeGuard runs the decode of untrusted bytes (a file read from a drive, a message of a peer) and turns a
/// panic inside it into an error: a damaged input must degrade to a failed load, never take the process down.
pub fn decode_guard<T>(what: &str, f: impl FnOnce() -> Result<T>) -> Result<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(value) => value,
        Err(_) => Err(anyhow::anyhow!("{what}: decoder failed on malformed input")),
    }
}

/// Wrap adds msgp error context (the Go `msgp.WrapError(err, ctx...)` idiom) to a result.
pub fn wrap<T>(result: Result<T>, ctx: &[&str]) -> Result<T> {
    result.map_err(|error| wrap_error(error, ctx))
}

/// Nilable carries a Go slice or map together with its nil-ness. Go distinguishes a nil
/// slice/map from an empty one on the wire (`allownil` fields write nil, `omitempty` fields
/// skip nil); a bare Vec/HashMap cannot. Default is nil. Mutable access marks the value non-nil
/// (append / insert / assignment in Go), and `PartialEq` ignores nil-ness like `len()==0`.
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
    /// nil is the Go `nil` slice/map.
    pub fn nil() -> Self {
        Self::default()
    }
    /// make is the Go `make(...)` / empty non-nil value.
    pub fn make() -> Self {
        Nilable { value: T::default(), nil: false }
    }
    /// set_nil resets to Go `nil`.
    pub fn set_nil(&mut self) {
        self.value = T::default();
        self.nil = true;
    }
}

impl<T> Nilable<T> {
    /// new wraps a non-nil value.
    pub fn new(value: T) -> Self {
        Nilable { value, nil: false }
    }
    /// is_nil reports `x == nil`.
    pub fn is_nil(&self) -> bool {
        self.nil
    }
    /// into_inner drops the nil-ness.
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

// ---- element defaults for the generated decoders ----
// The decoders build a fresh element/key/value of the destination's element type without naming it,
// so generated code needs no imports of the Rust types it touches.

pub fn opt_default<T: Default>(_: &Option<T>) -> T {
    T::default()
}

pub fn opt_box_default<T: Default>(_: &Option<Box<T>>) -> T {
    T::default()
}

/// Reads a nillable boxed message (Go `*T`): nil clears `slot`, anything else is decoded by `decode` into a fresh value
/// (errors carry `path`). The generated decoders call this instead of spelling out the nil branch per field.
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

pub fn opt_arc_default<T: Default>(_: &Option<Arc<T>>) -> T {
    T::default()
}

pub fn vec_default<T: Default>(_: &Vec<T>) -> T {
    T::default()
}

/// KeyDefault gives a default key for maps and sets.
pub trait KeyDefault {
    type K: Default;
    fn key_default(&self) -> Self::K {
        Self::K::default()
    }
}

/// ValDefault gives a default value for maps.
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
