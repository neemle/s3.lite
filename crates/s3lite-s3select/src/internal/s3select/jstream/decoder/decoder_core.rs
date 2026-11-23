use parking_lot::Mutex as PMutex;
use crate::internal::s3select::jstream::errors::{DecoderError, ERR_MAX_DEPTH, ERR_SYNTAX, ERR_UNEXPECTED_EOF};
use crate::internal::s3select::jstream::scanner::{Scanner, new_scanner};
use crate::prelude::{Error, Result};
use std::sync::Arc;
use crate::internal::s3select::jstream::scratch::Scratch;
use std::io::Read;
use crossbeam_channel::{Receiver, Sender, bounded};
use std::sync::atomic::Ordering;
use crate::internal::s3select::jstream::decoder::go_marshal::{num_value, utf16_decode_rune};
use crate::internal::s3select::jstream::decoder::any_value::AnyValue;
use crate::internal::s3select::jstream::decoder::string_state::StringState;

pub(crate) struct DecoderCore {
    pub(super) scanner: Scanner,

    pub(super) depth: isize,
    pub(super) scratch: Scratch,
    pub(super) meta_ch: Sender<serde_json::Value>,
    pub(super) err: Arc<PMutex<Option<s3lite_errkit::Shared>>>,

    // follow line position to add context to errors
    pub(super) line_no: isize,
    pub(super) line_start: i64,
}

impl std::ops::Deref for DecoderCore {
    type Target = Scanner;
    fn deref(&self) -> &Scanner {
        &self.scanner
    }
}

impl std::ops::DerefMut for DecoderCore {
    fn deref_mut(&mut self) -> &mut Scanner {
        &mut self.scanner
    }
}

impl DecoderCore {
/// Decode parses the JSON-encoded data and returns an interface value
    pub fn decode(&mut self) {
        // defer close(d.metaCh): the Sender is dropped together with the core
        self.skip_spaces();
        while self.remaining() > 0 {
            // the value of the top level is streamed, decoded to its end or not
            let (value, error) = self.any();
            let _ = self.meta_ch.send(value);
            if let Some(error) = error {
                *self.err.lock() = Some(s3lite_errkit::Shared::new(error));
                break;
            }
            self.skip_spaces();
        }
    }

/// the value of a member of an object or an array: the end of the input is an error
    pub(crate) fn value(&mut self) -> (serde_json::Value, Option<Error>) {
        if self.pos >= self.end.load(Ordering::SeqCst) {
            return (serde_json::Value::Null, Some(self.mk_error(ERR_UNEXPECTED_EOF, None)));
        }
        self.any()
    }

/// any used to decode any valid JSON value, and returns an
    /// interface{} that holds the actual data
    pub(crate) fn any(&mut self) -> AnyValue {
        match self.cur() {
            b'"' => {
                let (i, error) = self.string();
                (serde_json::Value::String(i), error)
            }
            b'0'..=b'9' => {
                let (i, error) = self.number();
                (num_value(i), error)
            }
            b'-' => self.negative_number(),
            b'f' => self.literal(b"alse", serde_json::Value::Bool(false), "in literal false"),
            b't' => self.literal(b"rue", serde_json::Value::Bool(true), "in literal true"),
            b'n' => self.literal(b"ull", serde_json::Value::Null, "in literal null"),
            b'[' => {
                let (i, error) = self.array();
                (serde_json::Value::Array(i), error)
            }
            b'{' => self.object(),
            _ => (serde_json::Value::Null, Some(self.mk_error(ERR_SYNTAX, Some("looking for beginning of value")))),
        }
    }

// a number after reading `-`
    pub(super) fn negative_number(&mut self) -> AnyValue {
        let byte = self.next();
        if !byte.is_ascii_digit() {
            return (serde_json::Value::Null, Some(self.mk_error(ERR_SYNTAX, Some("in negative numeric literal"))));
        }
        let (n, error) = self.number();
        if let Some(error) = error {
            return (serde_json::Value::Null, Some(error));
        }
        (num_value(-n), None)
    }

// the literal `true` / `false` / `null`: its first byte was read, `rest` are the bytes that must follow
    pub(super) fn literal(&mut self, rest: &[u8], value: serde_json::Value, what: &str) -> AnyValue {
        if self.remaining() < rest.len() as i64 {
            return (serde_json::Value::Null, Some(self.mk_error(ERR_UNEXPECTED_EOF, None)));
        }
        //nolint:gocritic
        if rest.iter().all(|&byte| self.next() == byte) {
            return (value, None);
        }
        (serde_json::Value::Null, Some(self.mk_error(ERR_SYNTAX, Some(what))))
    }

/// string called by `any` or `object`(for map keys) after reading `"`
    pub fn string(&mut self) -> (std::string::String, Option<Error>) {
        self.scratch.reset();
        let mut byte = self.next();

        // goto-based state machine: scan / scan_esc / scan_u
        let mut state = StringState::Scan;
        loop {
            let step = match state {
                StringState::Scan => self.scan_string_char(&mut byte),
                StringState::ScanEsc => self.scan_string_escape(&mut byte),
                StringState::ScanU => self.scan_string_unicode(&mut byte),
                StringState::Done => {
                    return (crate::internal::s3select::rawbytes::bytes_to_string(self.scratch.bytes()), None);
                }
            };
            match step {
                Ok(next) => state = next,
                Err(err) => return (std::string::String::new(), Some(err)),
            }
        }
    }

// scan: one ordinary character of a string
    pub(super) fn scan_string_char(&mut self, byte: &mut u8) -> Result<StringState> {
        if *byte == b'"' {
            return Ok(StringState::Done);
        }
        if *byte == b'\\' {
            *byte = self.next();
            return Ok(StringState::ScanEsc);
        }
        if *byte < 0x20 {
            return Err(self.mk_error(ERR_SYNTAX, Some("in string literal")));
        }
        // Coerce to well-formed UTF-8.
        self.scratch.add(*byte);
        if self.remaining() == 0 {
            return Err(self.mk_error(ERR_SYNTAX, Some("in string literal")));
        }
        *byte = self.next();
        Ok(StringState::Scan)
    }

// scan_esc: the character after a backslash
    pub(super) fn scan_string_escape(&mut self, byte: &mut u8) -> Result<StringState> {
        match *byte {
            b'"' | b'\\' | b'/' | b'\'' => self.scratch.add(*byte),
            b'u' => return Ok(StringState::ScanU),
            b'b' => self.scratch.add(0x08),
            b'f' => self.scratch.add(0x0c),
            b'n' => self.scratch.add(b'\n'),
            b'r' => self.scratch.add(b'\r'),
            b't' => self.scratch.add(b'\t'),
            _ => return Err(self.mk_error(ERR_SYNTAX, Some("in string escape code"))),
        }
        *byte = self.next();
        Ok(StringState::Scan)
    }

// scan_u: the four hex digits of a \u escape, joined with a following \u escape when they form a surrogate pair
    pub(super) fn scan_string_unicode(&mut self, byte: &mut u8) -> Result<StringState> {
        let rune = self.u4();
        if rune < 0 {
            return Err(self.mk_error(ERR_SYNTAX, Some("in unicode escape sequence")));
        }

        // check for proceeding surrogate pair
        *byte = self.next();
        if !(0xd800..0xe000).contains(&rune) || *byte != b'\\' {
            self.scratch.add_rune(rune);
            return Ok(StringState::Scan);
        }
        *byte = self.next();
        if *byte != b'u' {
            self.scratch.add_rune(rune);
            return Ok(StringState::ScanEsc);
        }

        let r2 = self.u4();
        if r2 < 0 {
            return Err(self.mk_error(ERR_SYNTAX, Some("in unicode escape sequence")));
        }

        // write surrogate pair
        self.scratch.add_rune(utf16_decode_rune(rune, r2));
        *byte = self.next();
        Ok(StringState::Scan)
    }

/// u4 reads four bytes following a \u escape
    pub(crate) fn u4(&mut self) -> i32 {
        // logic taken from:
        // github.com/buger/jsonparser/blob/master/escape.go#L20
        let mut digits: [i32; 4] = [0; 4];
        for i in 0..4 {
            let byte = self.next();
            if (b'0'..=b'9').contains(&byte) {
                digits[i] = (byte - b'0') as i32;
            } else if (b'A'..=b'F').contains(&byte) {
                digits[i] = (byte - b'A' + 10) as i32;
            } else if (b'a'..=b'f').contains(&byte) {
                digits[i] = (byte - b'a' + 10) as i32;
            } else {
                return -1;
            }
        }
        (digits[0] << 12) + (digits[1] << 8) + (digits[2] << 4) + digits[3]
    }

/// number called by `any` after reading number between 0 to 9
    pub(crate) fn number(&mut self) -> (f64, Option<Error>) {
        self.scratch.reset();

        let mut byte = self.cur();
        let mut n = self.number_digits(&mut byte);
        let is_float = match self.number_float_parts(&mut byte) {
            Ok(is_float) => is_float,
            Err(err) => return (0.0, Some(err)),
        };

        if is_float {
            match self.scratch_float() {
                Ok(parsed) => n = parsed,
                Err(err) => return (0.0, Some(err)),
            }
        }

        self.back();
        (n, None)
    }

// the leading digits of a number (without a fraction or an exponent); returns their integer value
    pub(super) fn number_digits(&mut self, byte: &mut u8) -> f64 {
        let mut n: f64 = 0.0;
        if *byte == b'0' {
            self.scratch.add(*byte);
            *byte = self.next();
        } else {
            // (a number starts with a digit)
            while byte.is_ascii_digit() {
                n = 10.0 * n + (*byte - b'0') as f64;
                self.scratch.add(*byte);
                *byte = self.next();
            }
        }
        n
    }

// the optional fraction and exponent of a number; whether there was one of them
    pub(super) fn number_float_parts(&mut self, byte: &mut u8) -> Result<bool> {
        let mut is_float = false;
        // . followed by 1 or more digits
        if *byte == b'.' {
            is_float = true;
            self.number_fraction(byte)?;
        }

        // e or E followed by an optional - or + and
        // 1 or more digits.
        if *byte == b'e' || *byte == b'E' {
            is_float = true;
            self.number_exponent(byte)?;
        }
        Ok(is_float)
    }
}
