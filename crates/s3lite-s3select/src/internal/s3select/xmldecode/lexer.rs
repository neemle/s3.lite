//! Byte level reading of encoding/xml: getc / ungetc / space / names / character data with entities.
use super::decoder::{Decoder, Name, XmlErr};
use super::names::*;

// what Decoder.text does after looking at one byte
enum Step {
    Next,
    Reset,
    Done,
    DoneTrunc,
    Fail,
}

impl<'a> Decoder<'a> {
    /// getc reads a single byte; at the end of the input the error is left in `err` and `None` is returned.
    pub(super) fn getc(&mut self) -> Option<u8> {
        if self.err.is_some() {
            return None;
        }
        let b = match self.data.get(self.pos) {
            Some(b) => *b,
            None => {
                self.err = Some(XmlErr::Eof);
                return None;
            }
        };
        self.pos += 1;
        if b == b'\n' {
            self.line += 1;
        }
        Some(b)
    }

    /// mustgetc reads a single byte; an end of input is a syntax error ("unexpected EOF").
    pub(super) fn mustgetc(&mut self) -> Option<u8> {
        let b = self.getc();
        if b.is_none() && self.err == Some(XmlErr::Eof) {
            self.err = Some(self.syntax_error("unexpected EOF"));
        }
        b
    }

    /// ungetc unreads the byte that was just read.
    pub(super) fn ungetc(&mut self, byte: u8) {
        if byte == b'\n' {
            self.line -= 1;
        }
        self.pos -= 1;
    }

    /// space skips spaces if any.
    pub(super) fn space(&mut self) {
        while let Some(b) = self.getc() {
            if !matches!(b, b' ' | b'\r' | b'\n' | b'\t') {
                self.ungetc(b);
                return;
            }
        }
    }

    /// readName reads a name and appends its bytes to buf; false when there is none.
    pub(super) fn read_name(&mut self) -> bool {
        let Some(first) = self.mustgetc() else { return false };
        if first < 0x80 && !is_name_byte(first) {
            self.ungetc(first);
            return false;
        }
        self.buf.push(first);
        loop {
            let Some(b) = self.mustgetc() else { return false };
            if b < 0x80 && !is_name_byte(b) {
                self.ungetc(b);
                return true;
            }
            self.buf.push(b);
        }
    }

    /// name: /first(first|second)*/. The error stays unset when the name is missing (the caller words it).
    pub(super) fn name(&mut self) -> Option<String> {
        self.buf.clear();
        if !self.read_name() {
            return None;
        }
        if !is_name(&self.buf) {
            let message = format!("invalid XML name: {}", String::from_utf8_lossy(&self.buf));
            self.err = Some(self.syntax_error(&message));
            return None;
        }
        Some(String::from_utf8_lossy(&self.buf).into_owned())
    }

    /// nsname: a name with a ':' stuck in the middle; the part before it is the name space identifier.
    pub(super) fn nsname(&mut self) -> Option<Name> {
        let s = self.name()?;
        if s.matches(':').count() > 1 {
            return None;
        }
        match s.split_once(':') {
            Some((space, local)) if !space.is_empty() && !local.is_empty() => {
                Some(Name { space: space.to_string(), local: local.to_string() })
            }
            _ => Some(Name { space: String::new(), local: s }),
        }
    }

    // the input ended inside <![CDATA[ ... ]]>: a plain EOF becomes a syntax error; no text either way
    fn unterminated_cdata(&mut self) -> Option<Vec<u8>> {
        if self.err == Some(XmlErr::Eof) {
            self.err = Some(self.syntax_error("unexpected EOF in CDATA section"));
        }
        None
    }

    /// text reads character data. `quote >= 0`: inside a quoted string; `cdata`: inside <![CDATA[ ... ]]>.
    pub(super) fn text(&mut self, quote: i32, cdata: bool) -> Option<Vec<u8>> {
        let (mut b0, mut b1, mut trunc) = (0u8, 0u8, 0usize);
        self.buf.clear();
        loop {
            let b = match self.getc() {
                Some(b) => b,
                None if cdata => return self.unterminated_cdata(),
                None => break,
            };
            match self.text_byte(b, (b0, b1), quote, cdata) {
                Step::Done => break,
                Step::DoneTrunc => {
                    trunc = 2;
                    break;
                }
                Step::Fail => return None,
                Step::Reset => (b0, b1) = (0, 0),
                Step::Next => (b0, b1) = (b1, b),
            }
        }
        let data = self.buf[..self.buf.len() - trunc].to_vec();
        self.check_chars(&data)?;
        Some(data)
    }

    fn text_byte(&mut self, byte: u8, previous: (u8, u8), quote: i32, cdata: bool) -> Step {
        let (b0, b1) = previous;
        // <![CDATA[ section ends with ]]>; it is an error in ordinary text but allowed in quoted strings
        if quote < 0 && b0 == b']' && b1 == b']' && byte == b'>' {
            if cdata {
                return Step::DoneTrunc;
            }
            self.err = Some(self.syntax_error("unescaped ]]> not in CDATA section"));
            return Step::Fail;
        }
        if byte == b'<' && !cdata {
            if quote >= 0 {
                self.err = Some(self.syntax_error("unescaped < inside quoted string"));
                return Step::Fail;
            }
            self.ungetc(b'<');
            return Step::Done;
        }
        if quote >= 0 && byte as i32 == quote {
            return Step::Done;
        }
        if byte == b'&' && !cdata {
            return if self.entity() { Step::Reset } else { Step::Fail };
        }
        // unescaped \r and \r\n are rewritten into \n
        if byte == b'\r' {
            self.buf.push(b'\n');
        } else if !(b1 == b'\r' && byte == b'\n') {
            self.buf.push(byte);
        }
        Step::Next
    }

    // inspect each rune for being a disallowed character
    fn check_chars(&mut self, data: &[u8]) -> Option<()> {
        let mut rest = data;
        while !rest.is_empty() {
            let (r, size) = decode_rune(rest);
            if r == 0xFFFD && size == 1 {
                self.err = Some(self.syntax_error("invalid UTF-8"));
                return None;
            }
            rest = &rest[size..];
            if !is_in_character_range(r) {
                self.err = Some(self.syntax_error(&format!("illegal character code U+{r:04X}")));
                return None;
            }
        }
        Some(())
    }

    // An entity reference (the '&' is already read). Appends its replacement text to buf, or fails with Go's message.
    fn entity(&mut self) -> bool {
        let before = self.buf.len();
        self.buf.push(b'&');
        let Some(b) = self.mustgetc() else { return false };
        let text = if b == b'#' {
            self.char_ref()
        } else {
            self.ungetc(b);
            self.named_ref(before)
        };
        match text {
            Err(()) => false,
            Ok(Some(t)) => {
                self.buf.truncate(before);
                self.buf.extend_from_slice(t.as_bytes());
                true
            }
            Ok(None) => self.bad_entity(before),
        }
    }

    fn bad_entity(&mut self, before: usize) -> bool {
        let mut ent = String::from_utf8_lossy(&self.buf[before..]).into_owned();
        if !ent.ends_with(';') {
            ent.push_str(" (no semicolon)");
        }
        self.err = Some(self.syntax_error(&format!("invalid character entity {ent}")));
        false
    }

    // &#123; / &#x1F; after the '#': Ok(Some(text)) for a valid reference, Ok(None) for an unknown one
    fn char_ref(&mut self) -> Result<Option<String>, ()> {
        self.buf.push(b'#');
        let mut b = self.mustgetc().ok_or(())?;
        let mut base = 10;
        if b == b'x' {
            base = 16;
            self.buf.push(b);
            b = self.mustgetc().ok_or(())?;
        }
        let start = self.buf.len();
        while b.is_ascii_digit() || (base == 16 && matches!(b, b'a'..=b'f' | b'A'..=b'F')) {
            self.buf.push(b);
            b = self.mustgetc().ok_or(())?;
        }
        if b != b';' {
            self.ungetc(b);
            return Ok(None);
        }
        let digits = String::from_utf8_lossy(&self.buf[start..]).into_owned();
        self.buf.push(b';');
        Ok(u64::from_str_radix(&digits, base).ok().filter(|n| *n <= 0x10FFFF).map(|n| rune_string(n as u32)))
    }

    // &name; : the five predefined entities
    fn named_ref(&mut self, before: usize) -> Result<Option<String>, ()> {
        if !self.read_name() && self.err.is_some() {
            return Err(());
        }
        let b = self.mustgetc().ok_or(())?;
        if b != b';' {
            self.ungetc(b);
            return Ok(None);
        }
        let name = self.buf[before + 1..].to_vec();
        self.buf.push(b';');
        if !is_name(&name) {
            return Ok(None);
        }
        Ok(match name.as_slice() {
            b"lt" => Some("<".to_string()),
            b"gt" => Some(">".to_string()),
            b"amp" => Some("&".to_string()),
            b"apos" => Some("'".to_string()),
            b"quot" => Some("\"".to_string()),
            _ => None,
        })
    }
}

// string(rune(n)): a surrogate is not a valid rune and becomes U+FFFD
fn rune_string(n: u32) -> String {
    char::from_u32(n).unwrap_or('\u{FFFD}').to_string()
}

/// utf8.DecodeRune: (RuneError, 1) for an invalid sequence.
fn decode_rune(bytes: &[u8]) -> (u32, usize) {
    let n = match bytes[0] {
        0..=0x7F => 1,
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => return (0xFFFD, 1),
    };
    match bytes.get(..n).and_then(|s| std::str::from_utf8(s).ok()).and_then(|s| s.chars().next()) {
        Some(c) => (c as u32, n),
        None => (0xFFFD, 1),
    }
}
