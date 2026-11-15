//! PORT OF go-src/internal/s3select/jstream/errors.go (52 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

/// Predefined errors
pub const ErrSyntax: DecoderError = DecoderError { msg: "invalid character", context: String::new(), pos: [0, 0], atChar: 0, readerErr: None };
pub const ErrUnexpectedEOF: DecoderError = DecoderError { msg: "unexpected end of JSON input", context: String::new(), pos: [0, 0], atChar: 0, readerErr: None };
pub const ErrMaxDepth: DecoderError = DecoderError { msg: "maximum recursion depth exceeded", context: String::new(), pos: [0, 0], atChar: 0, readerErr: None };

/// line number, byte offset where error occurred
pub type errPos = [isize; 2];

/// DecoderError contains a detailed decoding error.
#[derive(Debug, Clone)]
pub struct DecoderError {
    pub msg: &'static str,   // description of error
    pub context: String,     // additional error context
    pub pos: errPos,
    pub atChar: u8,
    pub readerErr: Option<std::sync::Arc<Error>>, // underlying reader error, if any
}

impl DecoderError {
    /// ReaderErr returns the underlying error.
    pub fn ReaderErr(&self) -> Option<&Error> {
        self.readerErr.as_deref()
    }

    /// Error returns a string representation of the error.
    pub fn Error(&self) -> String {
        let loc = format!("{} [{},{}]", quoteChar(self.atChar), self.pos[0], self.pos[1]);
        let mut s = format!("{} {}: {}", self.msg, self.context, loc);
        if let Some(readerErr) = &self.readerErr {
            s += &("\nreader error: ".to_string() + &readerErr.to_string());
        }
        s
    }
}

impl std::fmt::Display for DecoderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}

impl std::error::Error for DecoderError {}

/// quoteChar formats c as a quoted character literal
pub fn quoteChar(c: u8) -> String {
    // special cases - different from quoted strings
    if c == b'\'' {
        return "'\\''".to_string();
    }
    if c == b'"' {
        return "'\"'".to_string();
    }

    // use quoted string with different quotation marks
    // strconv.Quote(string(c)): string(byte) is the rune U+00XX
    let s = strconvQuote(c);
    format!("'{}'", &s[1..s.len() - 1])
}

/// strconv.Quote for a single rune in the Latin-1 range
fn strconvQuote(c: u8) -> String {
    let body = match c {
        0x07 => "\\a".to_string(),
        0x08 => "\\b".to_string(),
        0x0c => "\\f".to_string(),
        b'\n' => "\\n".to_string(),
        b'\r' => "\\r".to_string(),
        b'\t' => "\\t".to_string(),
        0x0b => "\\v".to_string(),
        b'\\' => "\\\\".to_string(),
        b'"' => "\\\"".to_string(),
        0x00..=0x1f | 0x7f => format!("\\x{:02x}", c),
        0x80..=0xa0 | 0xad => format!("\\u{:04x}", c),
        _ => (c as char).to_string(),
    };
    format!("\"{}\"", body)
}
