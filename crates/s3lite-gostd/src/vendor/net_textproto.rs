//! vendor shim `net_textproto` (owner: G2) -- port of the parts of Go's `net/textproto` that are used.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::collections::HashMap as StdHashMap;
use std::fmt;
use std::io::BufRead;
use std::ops::{Deref, DerefMut};

use s3lite_urlkit::Values;

/// A ProtocolError describes a protocol violation such as a malformed response or request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtocolError(pub String);

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ProtocolError {}

/// An Error represents a numeric error response from a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub Code: i32,
    pub Msg: String,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:03} {}", self.Code, self.Msg)
    }
}
impl std::error::Error for Error {}

fn validHeaderFieldByte(c: u8) -> bool {
    // RFC 7230 token characters.
    c.is_ascii_alphanumeric()
        || matches!(c, b'!' | b'#' | b'$' | b'%' | b'&' | 0x27 | b'*' | b'+' | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~')
}

/// CanonicalMIMEHeaderKey returns the canonical format of the MIME header key s.
/// If s contains a space or invalid header field bytes, it is returned without modifications.
pub fn CanonicalMIMEHeaderKey(s: &str) -> String {
    let b = s.as_bytes();
    // Quick check for canonical encoding.
    let mut upper = true;
    let mut canonical = true;
    for &c in b {
        if !validHeaderFieldByte(c) {
            return s.to_string();
        }
        if upper && c.is_ascii_lowercase() {
            canonical = false;
        }
        if !upper && c.is_ascii_uppercase() {
            canonical = false;
        }
        upper = c == b'-';
    }
    if canonical {
        return s.to_string();
    }
    let mut out = Vec::with_capacity(b.len());
    let mut upper = true;
    for &c in b {
        let c2 = if upper { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() };
        out.push(c2);
        upper = c == b'-';
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// TrimString returns s without leading and trailing ASCII space.
pub fn TrimString(s: &str) -> String {
    s.trim_matches(|c| c == ' ' || c == '\t').to_string()
}

/// TrimBytes returns b without leading and trailing ASCII space.
pub fn TrimBytes(b: &[u8]) -> Vec<u8> {
    let mut s = 0;
    let mut e = b.len();
    while s < e && (b[s] == b' ' || b[s] == b'\t') {
        s += 1;
    }
    while e > s && (b[e - 1] == b' ' || b[e - 1] == b'\t') {
        e -= 1;
    }
    b[s..e].to_vec()
}

/// A MIMEHeader represents a MIME-style header mapping keys to sets of values.
/// It is also the representation of net/http's `Header` (net_http::Header is an alias of this type).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct MIMEHeader(pub StdHashMap<String, Vec<String>>);

// encoding/json writes map keys sorted; a nil Header (and a nil value slice) is `null`.
impl Serialize for MIMEHeader {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_map(self.0.iter().collect::<std::collections::BTreeMap<_, _>>())
    }
}

impl Deref for MIMEHeader {
    type Target = StdHashMap<String, Vec<String>>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl DerefMut for MIMEHeader {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl MIMEHeader {
    pub fn new() -> MIMEHeader {
        MIMEHeader(StdHashMap::new())
    }

    pub fn with_capacity(n: usize) -> MIMEHeader {
        MIMEHeader(StdHashMap::with_capacity(n))
    }

    /// Add adds the key, value pair to the header (key is canonicalized).
    pub fn Add<K: AsRef<str>, V: AsRef<str>>(&mut self, key: K, value: V) {
        let k = CanonicalMIMEHeaderKey(key.as_ref());
        self.0.entry(k).or_default().push(value.as_ref().to_string());
    }

    /// Set sets the header entries associated with key to the single element value.
    pub fn Set<K: AsRef<str>, V: AsRef<str>>(&mut self, key: K, value: V) {
        self.0.insert(CanonicalMIMEHeaderKey(key.as_ref()), vec![value.as_ref().to_string()]);
    }

    /// Get gets the first value associated with the given key ("" if none).
    pub fn Get<K: AsRef<str>>(&self, key: K) -> String {
        let k = CanonicalMIMEHeaderKey(key.as_ref());
        match self.0.get(&k) {
            Some(v) if !v.is_empty() => v[0].clone(),
            _ => String::new(),
        }
    }

    /// Values returns all values associated with the given key.
    pub fn Values<K: AsRef<str>>(&self, key: K) -> Vec<String> {
        let k = CanonicalMIMEHeaderKey(key.as_ref());
        self.0.get(&k).cloned().unwrap_or_default()
    }

    /// Has reports whether the header has the given (canonicalized) key.
    pub fn Has<K: AsRef<str>>(&self, key: K) -> bool {
        self.0.contains_key(&CanonicalMIMEHeaderKey(key.as_ref()))
    }

    /// Del deletes the values associated with key.
    pub fn Del<K: AsRef<str>>(&mut self, key: K) {
        self.0.remove(&CanonicalMIMEHeaderKey(key.as_ref()));
    }

    /// Clone returns a copy of the header.
    pub fn Clone(&self) -> MIMEHeader {
        self.clone()
    }

    /// Write writes a header in wire format (sorted by key).
    pub fn Write(&self, w: &mut dyn std::io::Write) -> std::io::Result<()> {
        let mut keys: Vec<&String> = self.0.keys().collect();
        keys.sort();
        for k in keys {
            for v in &self.0[k] {
                let v: String = v.replace('\n', " ").replace('\r', " ");
                write!(w, "{}: {}\r\n", k, v.trim())?;
            }
        }
        Ok(())
    }
}

impl From<StdHashMap<String, Vec<String>>> for MIMEHeader {
    fn from(m: StdHashMap<String, Vec<String>>) -> Self {
        MIMEHeader(m)
    }
}
impl From<&StdHashMap<String, Vec<String>>> for MIMEHeader {
    fn from(m: &StdHashMap<String, Vec<String>>) -> Self {
        MIMEHeader(m.clone())
    }
}
impl From<Values> for MIMEHeader {
    fn from(v: Values) -> Self {
        MIMEHeader(v.0)
    }
}
impl From<&Values> for MIMEHeader {
    fn from(v: &Values) -> Self {
        MIMEHeader(v.0.clone())
    }
}
impl From<MIMEHeader> for Values {
    fn from(v: MIMEHeader) -> Self {
        Values(v.0)
    }
}
impl From<&MIMEHeader> for Values {
    fn from(v: &MIMEHeader) -> Self {
        Values(v.0.clone())
    }
}
impl From<&MIMEHeader> for MIMEHeader {
    fn from(v: &MIMEHeader) -> Self {
        v.clone()
    }
}
impl From<MIMEHeader> for StdHashMap<String, Vec<String>> {
    fn from(v: MIMEHeader) -> Self {
        v.0
    }
}
impl<const N: usize> From<[(String, Vec<String>); N]> for MIMEHeader {
    fn from(a: [(String, Vec<String>); N]) -> Self {
        MIMEHeader(a.into_iter().collect())
    }
}
impl FromIterator<(String, Vec<String>)> for MIMEHeader {
    fn from_iter<T: IntoIterator<Item = (String, Vec<String>)>>(iter: T) -> Self {
        MIMEHeader(iter.into_iter().collect())
    }
}
impl IntoIterator for MIMEHeader {
    type Item = (String, Vec<String>);
    type IntoIter = std::collections::hash_map::IntoIter<String, Vec<String>>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}
impl<'a> IntoIterator for &'a MIMEHeader {
    type Item = (&'a String, &'a Vec<String>);
    type IntoIter = std::collections::hash_map::Iter<'a, String, Vec<String>>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// ReadMIMEHeader reads a MIME-style header from r (up to and including the blank line).
pub fn ReadMIMEHeader(r: &mut dyn BufRead) -> Result<MIMEHeader> {
    let mut m = MIMEHeader::new();
    let mut lastKey: Option<String> = None;
    loop {
        let mut line = String::new();
        let n = r.read_line(&mut line)?;
        if n == 0 {
            if m.is_empty() && lastKey.is_none() {
                return Err(anyhow::Error::new(std::io::Error::from(std::io::ErrorKind::UnexpectedEof)));
            }
            return Ok(m);
        }
        let l = line.trim_end_matches(|c| c == '\r' || c == '\n');
        if l.is_empty() {
            return Ok(m);
        }
        if l.starts_with(' ') || l.starts_with('\t') {
            // continuation line
            if let Some(k) = &lastKey {
                if let Some(vs) = m.0.get_mut(k)
                    && let Some(last) = vs.last_mut() {
                        last.push(' ');
                        last.push_str(l.trim());
                    }
                continue;
            }
            return Err(anyhow::Error::new(ProtocolError(format!("malformed MIME header initial line: {}", l))));
        }
        let (k, v) = match l.split_once(':') {
            Some(kv) => kv,
            None => return Err(anyhow::Error::new(ProtocolError(format!("malformed MIME header line: {}", l)))),
        };
        if k.is_empty() || !k.bytes().all(validHeaderFieldByte) {
            return Err(anyhow::Error::new(ProtocolError(format!("malformed MIME header line: {}", l))));
        }
        let key = CanonicalMIMEHeaderKey(k);
        m.0.entry(key.clone()).or_default().push(TrimString(v));
        lastKey = Some(key);
    }
}

// Header values are arbitrary bytes in Go (user metadata may be any bytes) while the port keeps `Header` values as
// String. The escape below keeps every byte: it is the same algorithm as vendor::msgp::GoStringFromBytes /
// GoStringToBytes (copied so the shims stay independent; tests/golden_manual.rs checks the two agree), so a value
// that comes in on an HTTP header goes out through msgp (xl.meta) and back on the wire byte for byte.
/// GoByteEscape marks an escaped byte in a Rust String that carries Go string bytes. Go strings hold any
/// bytes (a msgp 'str' is not validated), a Rust String only UTF-8. GoStringFromBytes keeps every byte of an
/// invalid sequence by writing GoByteEscape followed by U+F700+byte (U+F780..U+F7FF), and doubles a genuine
/// GoByteEscape; GoStringToBytes reverses it. The marker is a Unicode noncharacter (U+FDD0), which does not
/// occur in interchanged text, so ordinary strings (valid UTF-8) pass through untouched and the round trip
/// is exact for every byte sequence.
const GoByteEscape: char = '\u{FDD0}';

fn headerPushEscaped(out: &mut String, s: &str) {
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
/// (see the note on GoByteEscape).
pub fn HeaderValueString(v: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(v)
        && !s.contains(GoByteEscape) {
            return s.to_owned();
        }
    let mut out = String::with_capacity(v.len() + 8);
    let mut rest = v;
    while !rest.is_empty() {
        match std::str::from_utf8(rest) {
            Ok(s) => {
                headerPushEscaped(&mut out, s);
                break;
            }
            Err(e) => {
                let (valid, after) = rest.split_at(e.valid_up_to());
                if let Ok(s) = std::str::from_utf8(valid) {
                    headerPushEscaped(&mut out, s);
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
pub fn HeaderValueBytes(s: &str) -> std::borrow::Cow<'_, [u8]> {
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

impl MIMEHeader {
    /// AddBytes is Add for a value read off the wire: the bytes of a header value are arbitrary in Go, none is lost.
    pub fn AddBytes<K: AsRef<str>>(&mut self, key: K, value: &[u8]) {
        self.Add(key, HeaderValueString(value));
    }

    /// WireBytes returns the bytes to send for a value stored by AddBytes (or by Add / Set with a plain string).
    pub fn WireBytes<'a>(&self, value: &'a str) -> std::borrow::Cow<'a, [u8]> {
        HeaderValueBytes(value)
    }
}


// Bridges to the `http` crate for the callers that still hold a shim header while the crates below take `http::HeaderMap`.
impl MIMEHeader {
    /// The header as an `http::HeaderMap`: names lower-cased, values as the wire carries them (an entry whose name or
    /// value `http` rejects is dropped).
    pub fn to_header_map(&self) -> http::HeaderMap {
        let mut out = http::HeaderMap::with_capacity(self.0.len());
        for (name, values) in &self.0 {
            let Ok(name) = http::HeaderName::from_bytes(name.to_ascii_lowercase().as_bytes()) else { continue };
            for v in values {
                if let Ok(value) = http::HeaderValue::from_bytes(&HeaderValueBytes(v)) {
                    out.append(name.clone(), value);
                }
            }
        }
        out
    }

    /// Sets the entries of an `http::HeaderMap`: a name present in the map replaces the entry of this header, its values
    /// are added in order (keys in canonical form, values escaped as `AddBytes` does).
    pub fn set_from_header_map(&mut self, map: &http::HeaderMap) {
        for name in map.keys() {
            self.Del(name.as_str());
        }
        for (name, value) in map {
            self.AddBytes(name.as_str(), value.as_bytes());
        }
    }
}
