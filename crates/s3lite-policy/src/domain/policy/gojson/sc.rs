use std::fmt::Write as _;
use crate::domain::policy::gojson::k::K;
use crate::domain::policy::gojson::node::Node;
use crate::domain::policy::gojson::scan_err::ScanErr;
use crate::domain::policy::gojson::sr::SR;
use crate::domain::policy::gojson::rune_quote::{bad_at, go_string_from_bytes, has_escaped_utf16_prefix, invalid_escape};
use crate::domain::policy::gojson::frame::Frame;
use crate::domain::policy::gojson::constants::MAX_DEPTH;

pub(super) struct Sc<'a> {
    pub(super) bytes: &'a [u8],
    pub(super) i: usize,
}

impl<'a> Sc<'a> {
pub(super) fn skip_ws(&mut self) {
        while self.i < self.bytes.len() && matches!(self.bytes[self.i], b' ' | b'\t' | b'\r' | b'\n') {
            self.i += 1;
        }
    }

pub(super) fn next(&mut self) -> SR<u8> {
        let byte = *self.bytes.get(self.i).ok_or(ScanErr::Eof)?;
        self.i += 1;
        Ok(byte)
    }

pub(super) fn peek(&self) -> Option<u8> {
        self.bytes.get(self.i).copied()
    }

/// bad - an invalid character error at the byte just consumed.
    pub(super) fn bad(&self, ctx: &str) -> ScanErr {
        bad_at(self.bytes, self.i - 1, ctx)
    }

/// literal - after the first letter of true/false/null: the rest has to follow.
    fn literal(&mut self, word: &str) -> SR<()> {
        for expect in word.bytes().skip(1) {
            let byte = self.next()?;
            if byte != expect {
                return Err(self.bad(&format!("in literal {} (expecting '{}')", word, expect as char)));
            }
        }
        Ok(())
    }

pub(super) fn digits(&mut self) -> usize {
        let start = self.i;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.i += 1;
        }
        self.i - start
    }

/// number - after the first byte (already consumed, a '-' or a digit) of a number literal.
    pub(super) fn number(&mut self, first: u8) -> SR<String> {
        let start = self.i - 1;
        if first == b'-' {
            match self.next()? {
                b'0' => {}
                b'1'..=b'9' => {
                    self.digits();
                }
                _ => return Err(self.bad("in numeric literal")),
            }
        } else if first != b'0' {
            self.digits();
        }
        self.number_fraction()?;
        self.number_exponent()?;
        Ok(String::from_utf8_lossy(&self.bytes[start..self.i]).into_owned())
    }

/// need_digit - a digit has to follow (the number ends early otherwise).
    fn need_digit(&mut self) -> SR<()> {
        match self.peek() {
            None => Err(ScanErr::Eof),
            Some(b'0'..=b'9') => {
                self.digits();
                Ok(())
            }
            Some(_) => Err(bad_at(self.bytes, self.i, "in numeric literal")),
        }
    }

fn number_fraction(&mut self) -> SR<()> {
        if self.peek() != Some(b'.') {
            return Ok(());
        }
        self.i += 1;
        self.need_digit()
    }

fn number_exponent(&mut self) -> SR<()> {
        if !matches!(self.peek(), Some(b'e' | b'E')) {
            return Ok(());
        }
        self.i += 1;
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.i += 1;
        }
        self.need_digit()
    }

/// escape - after a backslash at index `bs`: the unescaped bytes are appended to `out`.
    fn escape(&mut self, bs: usize, out: &mut Vec<u8>) -> SR<()> {
        let byte = *self.bytes.get(bs + 1).ok_or(ScanErr::Eof)?;
        let simple = match byte {
            b'"' | b'\\' | b'/' => Some(byte),
            b'b' => Some(8),
            b'f' => Some(12),
            b'n' => Some(b'\n'),
            b'r' => Some(b'\r'),
            b't' => Some(b'\t'),
            _ => None,
        };
        if let Some(escape) = simple {
            out.push(escape);
            self.i = bs + 2;
            return Ok(());
        }
        if byte != b'u' {
            return Err(invalid_escape(&self.bytes[bs..(bs + 2).min(self.bytes.len())]));
        }
        let rune = self.unicode_escape(bs)?;
        let mut buffer = [0u8; 4];
        out.extend_from_slice(rune.encode_utf8(&mut buffer).as_bytes());
        Ok(())
    }

/// hex_at - the 16 bit value of the four hex digits at b[i..i+4].
    fn hex_at(&self, i: usize) -> Option<u32> {
        let digits = self.bytes.get(i..i + 4)?;
        digits.iter().try_fold(0u32, |accumulator, digit_byte| (*digit_byte as char).to_digit(16).map(|digit| accumulator * 16 + digit))
    }

/// unicode_escape - the rune of the \uXXXX escape at `bs` (a surrogate pair is joined, a lone surrogate is U+FFFD).
    fn unicode_escape(&mut self, bs: usize) -> SR<char> {
        let rest = &self.bytes[bs..];
        if rest.len() < 6 {
            return Err(if has_escaped_utf16_prefix(rest) { ScanErr::Eof } else { invalid_escape(rest) });
        }
        let Some(hi) = self.hex_at(bs + 2) else {
            return Err(invalid_escape(&rest[..6]));
        };
        self.i = bs + 6;
        if !(0xD800..0xDC00).contains(&hi) {
            return Ok(char::from_u32(hi).unwrap_or('\u{FFFD}'));
        }
        if self.bytes[self.i..].starts_with(b"\\u")
            && let Some(lo) = self.hex_at(self.i + 2).filter(|lo| (0xDC00..0xE000).contains(lo)) {
                self.i += 6;
                return Ok(char::from_u32(0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)).unwrap_or('\u{FFFD}'));
            }
        Ok('\u{FFFD}')
    }

/// string - after the opening quote; the unquoted text (invalid UTF-8 becomes U+FFFD per byte, like Go).
    fn string(&mut self) -> SR<String> {
        let mut out: Vec<u8> = Vec::new();
        loop {
            let byte = self.next()?;
            match byte {
                b'"' => return Ok(go_string_from_bytes(&out)),
                b'\\' => {
                    let bs = self.i - 1;
                    self.escape(bs, &mut out)?
                }
                0..=0x1f => return Err(self.bad("in string")),
                _ => out.push(byte),
            }
        }
    }

pub(super) fn key(&mut self, ctx: &str) -> SR<String> {
        self.skip_ws();
        let byte = self.next()?;
        if byte != b'"' {
            return Err(self.bad(ctx));
        }
        let k = self.string()?;
        self.skip_ws();
        let byte = self.next()?;
        if byte != b':' {
            return Err(self.bad("after object key"));
        }
        Ok(k)
    }

/// start - parses the beginning of a value: a scalar is returned, a container pushes its frame.
    pub(super) fn start(&mut self, stack: &mut Vec<Frame>) -> SR<Option<Node>> {
        self.skip_ws();
        let start = self.i;
        let byte = self.next()?;
        let k = match byte {
            b'{' => return self.open_object(stack, start),
            b'[' => return self.open_array(stack, start),
            b'"' => K::Str(self.string()?),
            b't' => self.literal("true").map(|_| K::Bool(true))?,
            b'f' => self.literal("false").map(|_| K::Bool(false))?,
            b'n' => self.literal("null").map(|_| K::Null)?,
            b'-' | b'0'..=b'9' => K::Num(self.number(byte)?),
            _ => return Err(self.bad("looking for beginning of value")),
        };
        Ok(Some(Node { k, start, end: self.i }))
    }

fn open_object(&mut self, stack: &mut Vec<Frame>, start: usize) -> SR<Option<Node>> {
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.i += 1;
            return Ok(Some(Node { k: K::Obj(Vec::new()), start, end: self.i }));
        }
        let k = self.key("looking for beginning of object key string")?;
        stack.push(Frame::Obj(start, Vec::new(), k));
        Ok(None)
    }

fn open_array(&mut self, stack: &mut Vec<Frame>, start: usize) -> SR<Option<Node>> {
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.i += 1;
            return Ok(Some(Node { k: K::Arr(Vec::new()), start, end: self.i }));
        }
        stack.push(Frame::Arr(start, Vec::new()));
        Ok(None)
    }

/// after_array_element - ',' continues the array (None), ']' closes it.
    fn after_array_element(&mut self, stack: &mut Vec<Frame>, start: usize, elements: Vec<Node>) -> SR<Option<Node>> {
        self.skip_ws();
        match self.next()? {
            b',' => {
                stack.push(Frame::Arr(start, elements));
                Ok(None)
            }
            b']' => Ok(Some(Node { k: K::Arr(elements), start, end: self.i })),
            _ => Err(self.bad("after array element")),
        }
    }

/// after_object_value - ',' continues the object (None), '}' closes it.
    fn after_object_value(&mut self, stack: &mut Vec<Frame>, start: usize, members: Vec<(String, Node)>) -> SR<Option<Node>> {
        self.skip_ws();
        match self.next()? {
            b',' => {
                let k = self.key("looking for beginning of object key string")?;
                stack.push(Frame::Obj(start, members, k));
                Ok(None)
            }
            b'}' => Ok(Some(Node { k: K::Obj(members), start, end: self.i })),
            _ => Err(self.bad("after object key:value pair")),
        }
    }

/// attach - hands a finished node to its parent frame; Some(node) once the outermost value is complete.
    fn attach(&mut self, stack: &mut Vec<Frame>, mut node: Node) -> SR<Option<Node>> {
        loop {
            let closed = match stack.pop() {
                None => return Ok(Some(node)),
                Some(Frame::Arr(start, mut elements)) => {
                    elements.push(node);
                    self.after_array_element(stack, start, elements)?
                }
                Some(Frame::Obj(start, mut elements, k)) => {
                    elements.push((k, node));
                    self.after_object_value(stack, start, elements)?
                }
            };
            match closed {
                Some(n) => node = n,
                None => return Ok(None),
            }
        }
    }

/// step - parses the next value start and attaches what it completes; Some(root) once the value is done.
    fn step(&mut self, stack: &mut Vec<Frame>) -> SR<Option<Node>> {
        self.start(stack)?.map_or(Ok(None), |n| self.attach(stack, n))
    }

pub(super) fn value(&mut self) -> SR<Node> {
        let mut stack: Vec<Frame> = Vec::new();
        loop {
            if stack.len() > MAX_DEPTH {
                return Err(ScanErr::Syntax("exceeded max depth".to_string()));
            }
            if let Some(done) = self.step(&mut stack)? {
                return Ok(done);
            }
        }
    }
}
