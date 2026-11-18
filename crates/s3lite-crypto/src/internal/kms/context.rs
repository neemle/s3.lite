//! PORT OF go-src/internal/kms/context.go (259 lines)
#![warn(unused_must_use)]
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
    fn from(map: HashMap<String, String>) -> Self {
        Context(map)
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
    pub fn marshal_text(&self) -> Result<Vec<u8>> {
        let context = &self.0;
        // Pre-allocate a buffer - 128 bytes is an arbitrary
        // heuristic value that seems like a good starting size.
        let mut buffer: Vec<u8> = Vec::with_capacity(128);
        let mut sorted_keys: Vec<&String> = context.keys().collect();
        sorted_keys.sort();

        buffer.push(b'{');
        for (i, k) in sorted_keys.iter().enumerate() {
            if i > 0 {
                buffer.push(b',');
            }
            buffer.push(b'"');
            escape_string_json(&mut buffer, k);
            buffer.extend_from_slice(b"\":\"");
            escape_string_json(&mut buffer, &context[*k]);
            buffer.push(b'"');
        }
        buffer.push(b'}');
        Ok(buffer)
    }
}

// Adapted from Go stdlib.

pub(crate) static HEX_TABLE: &str = "0123456789abcdef";

// flushPending writes the pending unescaped run s[start..end] to dst.
fn flush_pending(destination: &mut Vec<u8>, text: &str, start: usize, end: usize) {
    if start < end {
        destination.extend_from_slice(text[start..end].as_bytes());
    }
}

// pushAsciiEscape writes the escape sequence for an ASCII byte that is not HTML-safe.
fn push_ascii_escape(destination: &mut Vec<u8>, byte: u8) {
    let hex = HEX_TABLE.as_bytes();
    destination.push(b'\\');
    match byte {
        b'\\' | b'"' => destination.push(byte),
        b'\n' => destination.push(b'n'),
        b'\r' => destination.push(b'r'),
        b'\t' => destination.push(b't'),
        _ => {
            // This encodes bytes < 0x20 except for \t, \n and \r.
            // If escapeHTML is set, it also escapes <, >, and &
            // because they can lead to security holes when
            // user-controlled strings are rendered into JSON
            // and served to some browsers.
            destination.extend_from_slice(b"u00");
            destination.push(hex[(byte >> 4) as usize]);
            destination.push(hex[(byte & 0xF) as usize]);
        }
    }
}

// specialRuneEscape returns the escape for a non-ASCII rune that must always be escaped.
//
// U+2028 is LINE SEPARATOR.
// U+2029 is PARAGRAPH SEPARATOR.
// They are both technically valid characters in JSON strings,
// but don't work in JSONP, which has to be evaluated as JavaScript,
// and can lead to security holes there. It is valid JSON to
// escape them, so we do so unconditionally.
// See http://timelessrepo.com/json-isnt-a-javascript-subset for discussion.
fn special_rune_escape(character: char, size: usize) -> Option<&'static [u8]> {
    match character {
        '\u{FFFD}' if size == 1 => Some(b"\\ufffd"),
        '\u{2028}' => Some(b"\\u2028"),
        '\u{2029}' => Some(b"\\u2029"),
        _ => None,
    }
}

// escapeStringJSON will escape a string for JSON and write it to dst.
pub(crate) fn escape_string_json(destination: &mut Vec<u8>, text: &str) {
    let sb = text.as_bytes();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < text.len() {
        let byte = sb[i];
        if byte < 0x80 {
            if !HTML_SAFE_SET[byte as usize] {
                flush_pending(destination, text, start, i);
                push_ascii_escape(destination, byte);
                start = i + 1;
            }
            i += 1;
            continue;
        }
        // utf8.DecodeRuneInString(s[i:])
        let character = text[i..].chars().next().unwrap();
        let size = character.len_utf8();
        if let Some(esc) = special_rune_escape(character, size) {
            flush_pending(destination, text, start, i);
            destination.extend_from_slice(esc);
            start = i + size;
        }
        i += size;
    }
    flush_pending(destination, text, start, text.len());
}

// htmlSafeSet holds the value true if the ASCII character with the given
// array position can be safely represented inside a JSON string, embedded
// inside of HTML <script> tags, without any additional escaping.
//
// All values are true except for the ASCII control characters (0-31), the
// double quote ("), the backslash character ("\"), HTML opening and closing
// tags ("<" and ">"), and the ampersand ("&").
pub(crate) static HTML_SAFE_SET: [bool; 128] = {
    let mut allowed = [false; 128];
    // ' ' (0x20) through '~' (0x7e), and '\u007f' are true ...
    let mut i = 0x20;
    while i <= 0x7f {
        allowed[i] = true;
        i += 1;
    }
    // ... except these
    allowed[b'"' as usize] = false;
    allowed[b'&' as usize] = false;
    allowed[b'<' as usize] = false;
    allowed[b'>' as usize] = false;
    allowed[b'\\' as usize] = false;
    allowed
};
