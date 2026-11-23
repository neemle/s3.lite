use parking_lot::Mutex as PMutex;
use crate::internal::s3select::jstream::errors::{DecoderError, ERR_MAX_DEPTH, ERR_SYNTAX, ERR_UNEXPECTED_EOF};
use crate::internal::s3select::jstream::scanner::{Scanner, new_scanner};
use crate::prelude::{Error, Result};
use std::sync::Arc;
use crate::internal::s3select::jstream::scratch::Scratch;
use std::io::Read;
use crossbeam_channel::{Receiver, Sender, bounded};
use std::sync::atomic::Ordering;
use crate::internal::s3select::jstream::decoder::decoder_core::DecoderCore;
use crate::internal::s3select::jstream::decoder::constants::MAX_DEPTH;

impl DecoderCore {
// `.` and the digits after it
    pub(super) fn number_fraction(&mut self, byte: &mut u8) -> Result<()> {
        self.scratch.add(*byte);

        // first char following must be digit
        *byte = self.next();
        if !byte.is_ascii_digit() {
            return Err(self.mk_error(ERR_SYNTAX, Some("after decimal point in numeric literal")));
        }
        self.scratch.add(*byte);

        loop {
            if self.remaining() == 0 {
                return Err(self.mk_error(ERR_UNEXPECTED_EOF, None));
            }
            *byte = self.next();
            if !byte.is_ascii_digit() {
                return Ok(());
            }
            self.scratch.add(*byte);
        }
    }

// `e` / `E`, an optional sign and the digits of the exponent
    pub(super) fn number_exponent(&mut self, byte: &mut u8) -> Result<()> {
        self.scratch.add(*byte);

        *byte = self.next();
        if *byte == b'+' || *byte == b'-' {
            self.scratch.add(*byte);
            *byte = self.next();
            if !byte.is_ascii_digit() {
                return Err(self.mk_error(ERR_SYNTAX, Some("in exponent of numeric literal")));
            }
            self.scratch.add(*byte);
        }
        // Go: `for ; c >= '0' && c <= '9'; c = d.next() { add }` -- after a sign the first digit is added a second
        // time (1e+5 reads as 1e+55); without a sign the loop starts at the first digit of the exponent
        while byte.is_ascii_digit() {
            self.scratch.add(*byte);
            *byte = self.next();
        }
        Ok(())
    }

// the number collected in the scratch buffer, parsed as a float
    pub(super) fn scratch_float(&self) -> Result<f64> {
        let sn = std::string::String::from_utf8_lossy(self.scratch.bytes()).into_owned();
        sn.parse::<f64>().map_err(Error::new)
    }

/// array accept valid JSON array value
    pub(crate) fn array(&mut self) -> (Vec<serde_json::Value>, Option<Error>) {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return (Vec::new(), Some(Error::new(ERR_MAX_DEPTH)));
        }

        let mut array: Vec<serde_json::Value> = Vec::new();
        let err = self.array_elements(&mut array);

        self.depth -= 1;
        (array, err)
    }

// the elements of an array up to the closing `]`; the error that stopped decoding, if any
    pub(super) fn array_elements(&mut self, array: &mut Vec<serde_json::Value>) -> Option<Error> {
        // look ahead for ] - if the array is empty.
        if self.skip_spaces() == b']' {
            return None;
        }

        loop {
            // scan:
            let (value, error) = self.value();
            if error.is_some() {
                return error;
            }
            array.push(value);

            // next token must be ',' or ']'
            match self.skip_spaces() {
                b',' => {
                    self.skip_spaces();
                }
                b']' => return None,
                _ => return Some(self.mk_error(ERR_SYNTAX, Some("after array element"))),
            }
        }
    }
}

impl DecoderCore {
/// object accept valid JSON array value (an object keeps the order of its keys); the object decoded so far comes
    /// with the error that stopped decoding
    pub(crate) fn object(&mut self) -> (serde_json::Value, Option<Error>) {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return (serde_json::Value::Null, Some(Error::new(ERR_MAX_DEPTH)));
        }

        let mut object = serde_json::Map::new();
        let err = self.object_members(&mut object);

        self.depth -= 1;
        (serde_json::Value::Object(object), err)
    }

// the key:value pairs of an object up to the closing `}`; the error that stopped decoding, if any
    pub(super) fn object_members(&mut self, object: &mut serde_json::Map<std::string::String, serde_json::Value>) -> Option<Error> {
        // if the object has no keys
        let mut byte = self.skip_spaces();
        if byte == b'}' {
            return None;
        }

        loop {
            let (k, value) = match self.object_member(byte) {
                Ok(member) => member,
                Err(err) => return Some(err),
            };
            object.insert(k, value);

            // next token must be ',' or '}'
            match self.skip_spaces() {
                b'}' => return None,
                b',' => byte = self.skip_spaces(),
                _ => return Some(self.mk_error(ERR_SYNTAX, Some("after object key:value pair"))),
            }
        }
    }

// one key:value pair; `c` is the first character of the key
    pub(super) fn object_member(&mut self, byte: u8) -> Result<(std::string::String, serde_json::Value)> {
        // read string key
        if byte != b'"' {
            return Err(self.mk_error(ERR_SYNTAX, Some("looking for beginning of object key string")));
        }
        let (k, error) = self.string();
        if let Some(error) = error {
            return Err(error);
        }

        // read colon before value
        if self.skip_spaces() != b':' {
            return Err(self.mk_error(ERR_SYNTAX, Some("after object key")));
        }

        // read value
        self.skip_spaces();
        let (value, error) = self.value();
        match error {
            Some(error) => Err(error),
            None => Ok((k, value)),
        }
    }

/// returns the next char after white spaces
    pub(crate) fn skip_spaces(&mut self) -> u8 {
        while self.pos < self.end.load(Ordering::SeqCst) {
            let byte = self.next();
            match byte {
                b'\n' => {
                    self.line_start = self.pos;
                    self.line_no += 1;
                    continue;
                }
                b' ' | b'\t' | b'\r' => continue,
                _ => return byte,
            }
        }
        0
    }

/// create syntax errors at current position, with optional context
    pub(crate) fn mk_error(&self, err: DecoderError, context: Option<&str>) -> Error {
        let mut err = err;
        if let Some(context) = context {
            err.context = context.to_string();
        }
        err.at_char = self.cur();
        err.pos[0] = self.line_no + 1;
        err.pos[1] = (self.pos - self.line_start) as isize;
        err.reader_err = self.reader_err.lock().clone();
        Error::new(err)
    }
}
