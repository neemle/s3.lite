// Go value semantics that the generated msgp code relies on and that Rust containers do not model.
// Not part of tinylib/msgp itself: helpers shared by the 1:1 ports of the *_gen.go bodies.
use super::*;
use anyhow::Result;
use chrono::{DateTime, TimeZone, Utc};
use indexmap::IndexMap;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// Seconds between the unix epoch and Go's zero time (0001-01-01T00:00:00Z).
pub const GoZeroTimeUnix: i64 = -62135596800;

/// goZeroTime returns Go's `time.Time{}` (year 1), the value msgp writes for an unset time.Time.
pub fn goZeroTime() -> DateTime<Utc> {
    Utc.timestamp_opt(GoZeroTimeUnix, 0).single().unwrap_or_default()
}

/// timeIsGoZero reports `t.IsZero()` in Go terms. The chrono default (unix epoch) is the
/// Rust spelling of "unset" for structs built with `Default::default()`, so it counts as zero too.
pub fn timeIsGoZero(t: &DateTime<Utc>) -> bool {
    let ns = t.timestamp_subsec_nanos();
    ns == 0 && (t.timestamp() == GoZeroTimeUnix || t.timestamp() == 0)
}

/// AppendGoTime is AppendTime for a Go `time.Time` field: a Rust-side unset value
/// (unix epoch from `Default`) is written as Go's zero time so Go reads it as `IsZero()`.
pub fn AppendGoTime(b: Vec<u8>, t: DateTime<Utc>) -> Vec<u8> {
    if t.timestamp() == 0 && t.timestamp_subsec_nanos() == 0 {
        return AppendTime(b, goZeroTime());
    }
    AppendTime(b, t)
}

/// ReadGoTimeBytes is ReadTimeBytes for a Go `time.Time` field. Go's zero time (year 1) is mapped to the
/// chrono default (unix epoch), the one "unset" value the Rust side uses everywhere; AppendGoTime maps it
/// back, so a decoded value re-encodes to the same bytes.
pub fn ReadGoTimeBytes(b: &[u8]) -> Result<(DateTime<Utc>, &[u8])> {
    let (t, rest) = ReadTimeBytes(b)?;
    if t.timestamp() == GoZeroTimeUnix && t.timestamp_subsec_nanos() == 0 {
        return Ok((DateTime::<Utc>::default(), rest));
    }
    Ok((t, rest))
}

/// IsNil reports whether the next object in b is a msgpack nil.
pub fn IsNil(b: &[u8]) -> bool {
    !b.is_empty() && b[0] == 0xc0
}

/// GoByteEscape marks an escaped byte in a Rust String that carries Go string bytes. Go strings hold any
/// bytes (a msgp 'str' is not validated), a Rust String only UTF-8. GoStringFromBytes keeps every byte of an
/// invalid sequence by writing GoByteEscape followed by U+F700+byte (U+F780..U+F7FF), and doubles a genuine
/// GoByteEscape; GoStringToBytes reverses it. The marker is a Unicode noncharacter (U+FDD0), which does not
/// occur in interchanged text, so ordinary strings (valid UTF-8) pass through untouched and the round trip
/// is exact for every byte sequence.
pub const GoByteEscape: char = '\u{FDD0}';

fn goPushEscaped(out: &mut String, s: &str) {
    if !s.contains(GoByteEscape) {
        out.push_str(s);
        return;
    }
    for c in s.chars() {
        out.push(c);
        if c == GoByteEscape {
            out.push(c);
        }
    }
}

/// GoStringFromBytes converts the bytes of a Go string to a Rust String without losing a byte
/// (see GoByteEscape).
pub fn GoStringFromBytes(v: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(v) {
        if !s.contains(GoByteEscape) {
            return s.to_owned();
        }
    }
    let mut out = String::with_capacity(v.len() + 8);
    let mut rest = v;
    while !rest.is_empty() {
        match std::str::from_utf8(rest) {
            Ok(s) => {
                goPushEscaped(&mut out, s);
                break;
            }
            Err(e) => {
                let (valid, after) = rest.split_at(e.valid_up_to());
                if let Ok(s) = std::str::from_utf8(valid) {
                    goPushEscaped(&mut out, s);
                }
                // error_len() is None for a sequence cut off by the end of the input: all of it is invalid.
                let n = e.error_len().unwrap_or(after.len()).max(1);
                for &b in &after[..n] {
                    out.push(GoByteEscape);
                    out.push(char::from_u32(0xF700 + b as u32).unwrap_or('\u{FFFD}'));
                }
                rest = &after[n..];
            }
        }
    }
    out
}

/// GoStringToBytes returns the bytes a Go string holds for a Rust String made by GoStringFromBytes
/// (the identity for every string that has no GoByteEscape).
pub fn GoStringToBytes(s: &str) -> std::borrow::Cow<'_, [u8]> {
    if !s.contains(GoByteEscape) {
        return std::borrow::Cow::Borrowed(s.as_bytes());
    }
    let mut out: Vec<u8> = Vec::with_capacity(s.len());
    let mut it = s.chars().peekable();
    let mut buf = [0u8; 4];
    while let Some(c) = it.next() {
        if c != GoByteEscape {
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            continue;
        }
        match it.peek().copied() {
            Some(n) if n == GoByteEscape => {
                it.next();
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
            Some(n) if (0xF780..=0xF7FF).contains(&(n as u32)) => {
                it.next();
                out.push((n as u32 - 0xF700) as u8);
            }
            _ => out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes()),
        }
    }
    std::borrow::Cow::Owned(out)
}

/// ReadStringBytesRaw reads a 'str' object without a UTF-8 check (Go strings are arbitrary bytes).
pub fn ReadStringBytesRaw(b: &[u8]) -> Result<(Vec<u8>, &[u8])> {
    let (v, rest) = ReadStringZC(b)?;
    Ok((v.to_vec(), rest))
}

/// DecodeGuard runs the decode of untrusted bytes (a file read from a drive, a message of a peer) and turns a
/// panic inside it into an error: a damaged input must degrade to a failed load, never take the process down.
pub fn DecodeGuard<T>(what: &str, f: impl FnOnce() -> Result<T>) -> Result<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(_) => Err(anyhow::anyhow!("{}: decoder failed on malformed input", what)),
    }
}

/// Wrap adds msgp error context (the Go `msgp.WrapError(err, ctx...)` idiom) to a result.
pub fn Wrap<T>(r: Result<T>, ctx: &[&str]) -> Result<T> {
    r.map_err(|e| WrapError(e, ctx))
}

/// Nilable carries a Go slice or map together with its nil-ness. Go distinguishes a nil
/// slice/map from an empty one on the wire (`allownil` fields write nil, `omitempty` fields
/// skip nil); a bare Vec/HashMap cannot. Default is nil. Mutable access marks the value non-nil
/// (append / insert / assignment in Go), and `PartialEq` ignores nil-ness like `len()==0`.
#[derive(Clone, Debug)]
pub struct Nilable<T> {
    v: T,
    nil: bool,
}

impl<T: Default> Default for Nilable<T> {
    fn default() -> Self {
        Nilable { v: T::default(), nil: true }
    }
}

impl<T: Default> Nilable<T> {
    /// nil is the Go `nil` slice/map.
    pub fn nil() -> Self {
        Self::default()
    }
    /// make is the Go `make(...)` / empty non-nil value.
    pub fn make() -> Self {
        Nilable { v: T::default(), nil: false }
    }
    /// set_nil resets to Go `nil`.
    pub fn set_nil(&mut self) {
        self.v = T::default();
        self.nil = true;
    }
}

impl<T> Nilable<T> {
    /// new wraps a non-nil value.
    pub fn new(v: T) -> Self {
        Nilable { v, nil: false }
    }
    /// is_nil reports `x == nil`.
    pub fn is_nil(&self) -> bool {
        self.nil
    }
    /// into_inner drops the nil-ness.
    pub fn into_inner(self) -> T {
        self.v
    }
}

impl<T> From<T> for Nilable<T> {
    fn from(v: T) -> Self {
        Nilable::new(v)
    }
}

impl<T> std::ops::Deref for Nilable<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.v
    }
}

impl<T> std::ops::DerefMut for Nilable<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.nil = false;
        &mut self.v
    }
}

impl<T: PartialEq> PartialEq for Nilable<T> {
    fn eq(&self, o: &Self) -> bool {
        self.v == o.v
    }
}

// ---- element defaults for the generated decoders ----
// The decoders build a fresh element/key/value of the destination's element type without naming it,
// so generated code needs no imports of the Rust types it touches.

pub fn box_default<T: Default>(_: &Box<T>) -> T {
    T::default()
}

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
