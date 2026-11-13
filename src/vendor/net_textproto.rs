//! vendor shim `net_textproto` (owner: G2) -- port of the parts of Go's `net/textproto` that are used.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use crate::prelude::*;
use std::collections::HashMap as StdHashMap;
use std::fmt;
use std::io::BufRead;
use std::ops::{Deref, DerefMut};

use super::net_url::Values;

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
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MIMEHeader(pub StdHashMap<String, Vec<String>>);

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
                if let Some(vs) = m.0.get_mut(k) {
                    if let Some(last) = vs.last_mut() {
                        last.push(' ');
                        last.push_str(l.trim());
                    }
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
