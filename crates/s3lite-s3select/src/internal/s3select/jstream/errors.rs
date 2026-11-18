//! PORT OF go-src/internal/s3select/jstream/errors.go (52 lines)
#![warn(unused_must_use)]
use crate::prelude::*;

/// Predefined errors
pub(crate) const ERR_SYNTAX: DecoderError = DecoderError { msg: "invalid character", context: String::new(), pos: [0, 0], at_char: 0, reader_err: None };
pub(crate) const ERR_UNEXPECTED_EOF: DecoderError = DecoderError { msg: "unexpected end of JSON input", context: String::new(), pos: [0, 0], at_char: 0, reader_err: None };
pub(crate) const ERR_MAX_DEPTH: DecoderError = DecoderError { msg: "maximum recursion depth exceeded", context: String::new(), pos: [0, 0], at_char: 0, reader_err: None };

/// line number, byte offset where error occurred
pub(crate) type ErrPos = [isize; 2];

/// DecoderError contains a detailed decoding error.
#[derive(Debug, Clone)]
pub(crate) struct DecoderError {
    pub msg: &'static str,   // description of error
    pub context: String,     // additional error context
    pub pos: ErrPos,
    pub at_char: u8,
    pub reader_err: Option<std::sync::Arc<Error>>, // underlying reader error, if any
}

impl DecoderError {

    /// Error returns a string representation of the error.
    pub fn error(&self) -> String {
        let loc = format!("{} [{},{}]", quote_char(self.at_char), self.pos[0], self.pos[1]);
        let mut message = format!("{} {}: {}", self.msg, self.context, loc);
        if let Some(reader_err) = &self.reader_err {
            message += &("\nreader error: ".to_string() + &reader_err.to_string());
        }
        message
    }
}

impl std::fmt::Display for DecoderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}

impl std::error::Error for DecoderError {}

/// quoteChar formats c as a quoted character literal
pub(crate) fn quote_char(byte: u8) -> String {
    // special cases - different from quoted strings
    if byte == b'\'' {
        return "'\\''".to_string();
    }
    if byte == b'"' {
        return "'\"'".to_string();
    }

    // use quoted string with different quotation marks
    // strconv.Quote(string(c)): string(byte) is the rune U+00XX
    let quoted = strconv_quote(byte);
    format!("'{}'", &quoted[1..quoted.len() - 1])
}

/// strconv.Quote for a single rune in the Latin-1 range
fn strconv_quote(byte: u8) -> String {
    let body = match byte {
        0x07 => "\\a".to_string(),
        0x08 => "\\b".to_string(),
        0x0c => "\\f".to_string(),
        b'\n' => "\\n".to_string(),
        b'\r' => "\\r".to_string(),
        b'\t' => "\\t".to_string(),
        0x0b => "\\v".to_string(),
        b'\\' => "\\\\".to_string(),
        b'"' => "\\\"".to_string(),
        0x00..=0x1f | 0x7f => format!("\\x{byte:02x}"),
        0x80..=0xa0 | 0xad => format!("\\u{byte:04x}"),
        _ => (byte as char).to_string(),
    };
    format!("\"{body}\"")
}
