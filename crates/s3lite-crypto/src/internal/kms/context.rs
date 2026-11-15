//! PORT OF go-src/internal/kms/context.go (259 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

// Context is a set of key-value pairs that
// are associated with a generate data encryption
// key (DEK).
//
// A KMS implementation may bind the context to the
// generated DEK such that the same context must be
// provided when decrypting an encrypted DEK.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Context(pub HashMap<String, String>);

impl<const N: usize> From<[(String, String); N]> for Context {
    fn from(arr: [(String, String); N]) -> Self {
        Context(HashMap::from(arr))
    }
}

impl From<HashMap<String, String>> for Context {
    fn from(m: HashMap<String, String>) -> Self {
        Context(m)
    }
}

impl std::ops::Deref for Context {
    type Target = HashMap<String, String>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Context {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Context {
    // MarshalText returns a canonical text representation of
    // the Context.

    // MarshalText sorts the context keys and writes the sorted
    // key-value pairs as canonical JSON object. The sort order
    // is based on the un-escaped keys. It never returns an error.
    pub fn MarshalText(&self) -> Result<Vec<u8>> {
        let c = &self.0;
        if c.len() == 0 {
            return Ok(vec![b'{', b'}']);
        }

        // Pre-allocate a buffer - 128 bytes is an arbitrary
        // heuristic value that seems like a good starting size.
        let mut b: Vec<u8> = Vec::with_capacity(128);
        if c.len() == 1 {
            for (k, v) in c.iter() {
                b.extend_from_slice(b"{\"");
                escapeStringJSON(&mut b, k);
                b.extend_from_slice(b"\":\"");
                escapeStringJSON(&mut b, v);
                b.extend_from_slice(b"\"}");
            }
            return Ok(b);
        }

        let mut sortedKeys: Vec<&String> = Vec::with_capacity(c.len());
        for k in c.keys() {
            sortedKeys.push(k);
        }
        sortedKeys.sort();

        b.push(b'{');
        for (i, k) in sortedKeys.iter().enumerate() {
            b.push(b'"');
            escapeStringJSON(&mut b, k);
            b.extend_from_slice(b"\":\"");
            escapeStringJSON(&mut b, &c[*k]);
            b.push(b'"');
            if i < sortedKeys.len() - 1 {
                b.push(b',');
            }
        }
        b.push(b'}');
        Ok(b)
    }
}

// Adapted from Go stdlib.

pub static hexTable: &str = "0123456789abcdef";

// escapeStringJSON will escape a string for JSON and write it to dst.
pub fn escapeStringJSON(dst: &mut Vec<u8>, s: &str) {
    let sb = s.as_bytes();
    let hex = hexTable.as_bytes();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < s.len() {
        let b = sb[i];
        if b < 0x80 {
            if htmlSafeSet[b as usize] {
                i += 1;
                continue;
            }
            if start < i {
                dst.extend_from_slice(s[start..i].as_bytes());
            }
            dst.push(b'\\');
            match b {
                b'\\' | b'"' => {
                    dst.push(b);
                }
                b'\n' => {
                    dst.push(b'n');
                }
                b'\r' => {
                    dst.push(b'r');
                }
                b'\t' => {
                    dst.push(b't');
                }
                _ => {
                    // This encodes bytes < 0x20 except for \t, \n and \r.
                    // If escapeHTML is set, it also escapes <, >, and &
                    // because they can lead to security holes when
                    // user-controlled strings are rendered into JSON
                    // and served to some browsers.
                    dst.extend_from_slice(b"u00");
                    dst.push(hex[(b >> 4) as usize]);
                    dst.push(hex[(b & 0xF) as usize]);
                }
            }
            i += 1;
            start = i;
            continue;
        }
        // utf8.DecodeRuneInString(s[i:])
        let c = s[i..].chars().next().unwrap();
        let size = c.len_utf8();
        if c == '\u{FFFD}' && size == 1 {
            if start < i {
                dst.extend_from_slice(s[start..i].as_bytes());
            }
            dst.extend_from_slice(b"\\ufffd");
            i += size;
            start = i;
            continue;
        }
        // U+2028 is LINE SEPARATOR.
        // U+2029 is PARAGRAPH SEPARATOR.
        // They are both technically valid characters in JSON strings,
        // but don't work in JSONP, which has to be evaluated as JavaScript,
        // and can lead to security holes there. It is valid JSON to
        // escape them, so we do so unconditionally.
        // See http://timelessrepo.com/json-isnt-a-javascript-subset for discussion.
        if c == '\u{2028}' || c == '\u{2029}' {
            if start < i {
                dst.extend_from_slice(s[start..i].as_bytes());
            }
            dst.extend_from_slice(b"\\u202");
            dst.push(hex[(c as u32 & 0xF) as usize]);
            i += size;
            start = i;
            continue;
        }
        i += size;
    }
    if start < s.len() {
        dst.extend_from_slice(s[start..].as_bytes());
    }
}

// htmlSafeSet holds the value true if the ASCII character with the given
// array position can be safely represented inside a JSON string, embedded
// inside of HTML <script> tags, without any additional escaping.
//
// All values are true except for the ASCII control characters (0-31), the
// double quote ("), the backslash character ("\"), HTML opening and closing
// tags ("<" and ">"), and the ampersand ("&").
pub static htmlSafeSet: [bool; 128] = {
    let mut a = [false; 128];
    // ' ' (0x20) through '~' (0x7e), and '\u007f' are true ...
    let mut i = 0x20;
    while i <= 0x7f {
        a[i] = true;
        i += 1;
    }
    // ... except these
    a[b'"' as usize] = false;
    a[b'&' as usize] = false;
    a[b'<' as usize] = false;
    a[b'>' as usize] = false;
    a[b'\\' as usize] = false;
    a
};
