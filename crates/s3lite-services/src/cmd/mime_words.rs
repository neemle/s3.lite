//! RFC 2047 encoded words for non-ASCII user metadata response headers (x-amz-meta-*): the B and Q encodings with the
//! splitting rules of Go's mime package, over the raw bytes of the stored value. The words are the wire bytes the Go
//! server sends (pinned by `golden_xml::mime_encoded_words`), so this stays an in-tree encoder.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

/// A WordEncoder is an RFC 2047 encoded-word encoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WordEncoder(u8);

/// BEncoding represents Base64 encoding scheme as defined by RFC 2045.
pub const BEncoding: WordEncoder = WordEncoder(b'b');
/// QEncoding represents the Q-encoding scheme as defined by RFC 2047.
pub const QEncoding: WordEncoder = WordEncoder(b'q');

const maxEncodedWordLen: usize = 75;
const maxContentLen: usize = maxEncodedWordLen - "=?UTF-8?q?".len() - "?=".len();

impl WordEncoder {
    /// Encode returns the encoded-word form of s. If s is ASCII without special characters, it is returned unchanged.
    /// The provided charset is the IANA charset name of s. It is case insensitive.
    pub fn Encode(&self, charset: &str, s: &str) -> String {
        self.EncodeBytes(charset, s.as_bytes())
    }

    /// EncodeBytes is Encode for a Go string that may hold bytes that are not UTF-8 (user metadata read from disk or from
    /// the wire): invalid bytes are encoded one by one, like Go's `utf8.DecodeRuneInString` reports them.
    pub fn EncodeBytes(&self, charset: &str, s: &[u8]) -> String {
        if !needsEncoding(s) {
            return String::from_utf8_lossy(s).into_owned();
        }
        self.encodeWord(charset, s)
    }

    /// EncodeGoStr is Encode for a String that carries the bytes of a Go string: bytes that are not UTF-8 are escaped as
    /// U+FDD0 followed by U+F700+byte (a genuine U+FDD0 is doubled), see msgp::GoStringFromBytes. The words are built over
    /// the original bytes, like Go encodes the raw string.
    pub fn EncodeGoStr(&self, charset: &str, s: &str) -> String {
        self.EncodeBytes(charset, &goStringBytes(s))
    }

    fn encodeWord(&self, charset: &str, s: &[u8]) -> String {
        let mut buf = String::new();
        self.openWord(&mut buf, charset);
        if self.0 == b'b' {
            self.bEncode(&mut buf, charset, s);
        } else {
            self.qEncode(&mut buf, charset, s);
        }
        self.closeWord(&mut buf);
        buf
    }

    fn openWord(&self, buf: &mut String, charset: &str) {
        buf.push_str("=?");
        buf.push_str(charset);
        buf.push('?');
        buf.push(self.0 as char);
        buf.push('?');
    }

    fn closeWord(&self, buf: &mut String) {
        buf.push_str("?=");
    }

    // splitWord closes the current encoded word and opens a new one.
    fn splitWord(&self, buf: &mut String, charset: &str) {
        self.closeWord(buf);
        buf.push(' ');
        self.openWord(buf, charset);
    }

    // bEncode encodes s using base64 encoding and writes it to buf (Go mime.WordEncoder.bEncode).
    fn bEncode(&self, buf: &mut String, charset: &str, s: &[u8]) {
        use base64::Engine;
        let enc = base64::engine::general_purpose::STANDARD;
        // maxBase64Len = base64.StdEncoding.DecodedLen(maxContentLen) (padded: n / 4 * 3)
        const maxBase64Len: usize = maxContentLen / 4 * 3;
        // If the charset is not UTF-8 or if the content is short, do not bother splitting the encoded-word.
        if !charset.eq_ignore_ascii_case("utf-8") || (s.len() + 2) / 3 * 4 <= maxContentLen {
            buf.push_str(&enc.encode(s));
            return;
        }
        let (mut currentLen, mut last) = (0usize, 0usize);
        let mut i = 0usize;
        while i < s.len() {
            // Multi-byte characters must not be split across encoded-words.
            let runeLen = runeLenAt(s, i);
            if currentLen + runeLen <= maxBase64Len {
                currentLen += runeLen;
            } else {
                buf.push_str(&enc.encode(&s[last..i]));
                self.splitWord(buf, charset);
                last = i;
                currentLen = runeLen;
            }
            i += runeLen;
        }
        buf.push_str(&enc.encode(&s[last..]));
    }

    // qEncode encodes s using Q encoding and writes it to buf. It splits the encoded-words when necessary.
    fn qEncode(&self, buf: &mut String, charset: &str, s: &[u8]) {
        // We only split encoded-words when the charset is UTF-8.
        if !charset.eq_ignore_ascii_case("utf-8") {
            for &b in s {
                writeQString(buf, b);
            }
            return;
        }
        let mut currentLen = 0usize;
        let mut i = 0usize;
        while i < s.len() {
            let b = s[i];
            let (runeLen, encLen);
            if b >= b' ' && b <= b'~' && b != b'=' && b != b'?' && b != b'_' {
                runeLen = 1;
                encLen = 1;
            } else {
                runeLen = runeLenAt(s, i);
                encLen = 3 * runeLen;
            }
            if currentLen + encLen > maxContentLen {
                self.splitWord(buf, charset);
                currentLen = 0;
            }
            for &b in &s[i..i + runeLen] {
                writeQString(buf, b);
            }
            currentLen += encLen;
            i += runeLen;
        }
    }
}

// goStringBytes reverses msgp::GoStringFromBytes (same algorithm as net_textproto::HeaderValueBytes; shims do not depend on
// each other).
fn goStringBytes(s: &str) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(s.len());
    let mut it = s.chars().peekable();
    let mut buf = [0u8; 4];
    while let Some(c) = it.next() {
        if c != '\u{FDD0}' {
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            continue;
        }
        match it.peek().copied() {
            Some(n) if n == '\u{FDD0}' => {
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
    out
}

// runeLenAt is the width utf8.DecodeRuneInString reports at s[i..]: 1 for an invalid encoding.
fn runeLenAt(s: &[u8], i: usize) -> usize {
    let chunk = &s[i..(i + 4).min(s.len())];
    match std::str::from_utf8(chunk) {
        Ok(st) => st.chars().next().map(|c| c.len_utf8()).unwrap_or(1),
        Err(e) if e.valid_up_to() > 0 => std::str::from_utf8(&chunk[..e.valid_up_to()]).unwrap().chars().next().map(|c| c.len_utf8()).unwrap_or(1),
        Err(_) => 1,
    }
}

fn writeQString(buf: &mut String, b: u8) {
    if b == b' ' {
        buf.push('_');
    } else if b >= b' ' && b <= b'~' && b != b'=' && b != b'?' && b != b'_' {
        buf.push(b as char);
    } else {
        buf.push_str(&format!("={:02X}", b));
    }
}

// needsEncoding reports whether s contains characters that require encoding.
fn needsEncoding(s: &[u8]) -> bool {
    s.iter().any(|&b| (b < b' ' || b > b'~') && b != b'\t')
}
