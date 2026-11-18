//! RFC 2047 encoded words for non-ASCII user metadata response headers (x-amz-meta-*): the B and Q encodings with the
//! splitting rules of Go's mime package, over the raw bytes of the stored value. The words are the wire bytes the Go
//! server sends (pinned by `golden_xml::mime_encoded_words`), so this stays an in-tree encoder.
#![warn(unused_must_use)]

/// A WordEncoder is an RFC 2047 encoded-word encoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WordEncoder(u8);

/// BEncoding represents Base64 encoding scheme as defined by RFC 2045.
pub const B_ENCODING: WordEncoder = WordEncoder(b'b');
/// QEncoding represents the Q-encoding scheme as defined by RFC 2047.
pub const Q_ENCODING: WordEncoder = WordEncoder(b'q');

const MAX_ENCODED_WORD_LEN: usize = 75;
const MAX_CONTENT_LEN: usize = MAX_ENCODED_WORD_LEN - "=?UTF-8?q?".len() - "?=".len();

impl WordEncoder {
    /// Encode returns the encoded-word form of s. If s is ASCII without special characters, it is returned unchanged.
    /// The provided charset is the IANA charset name of s. It is case insensitive.
    pub fn encode_value(&self, charset: &str, text: &str) -> String {
        self.encode_bytes(charset, text.as_bytes())
    }

    /// EncodeBytes is Encode for a Go string that may hold bytes that are not UTF-8 (user metadata read from disk or from
    /// the wire): invalid bytes are encoded one by one, like Go's `utf8.DecodeRuneInString` reports them.
    pub fn encode_bytes(&self, charset: &str, s: &[u8]) -> String {
        if !needs_encoding(s) {
            return String::from_utf8_lossy(s).into_owned();
        }
        self.encode_word(charset, s)
    }

    /// EncodeGoStr is Encode for a String that carries the bytes of a Go string: bytes that are not UTF-8 are escaped as
    /// U+FDD0 followed by U+F700+byte (a genuine U+FDD0 is doubled), see msgp::GoStringFromBytes. The words are built over
    /// the original bytes, like Go encodes the raw string.
    pub(crate) fn encode_go_str(&self, charset: &str, text: &str) -> String {
        self.encode_bytes(charset, &go_string_bytes(text))
    }

    fn encode_word(&self, charset: &str, s: &[u8]) -> String {
        let mut buffer = String::new();
        self.open_word(&mut buffer, charset);
        if self.0 == b'b' {
            self.b_encode(&mut buffer, charset, s);
        } else {
            self.q_encode(&mut buffer, charset, s);
        }
        self.close_word(&mut buffer);
        buffer
    }

    fn open_word(&self, buffer: &mut String, charset: &str) {
        buffer.push_str("=?");
        buffer.push_str(charset);
        buffer.push('?');
        buffer.push(self.0 as char);
        buffer.push('?');
    }

    fn close_word(&self, buffer: &mut String) {
        buffer.push_str("?=");
    }

    // splitWord closes the current encoded word and opens a new one.
    fn split_word(&self, buffer: &mut String, charset: &str) {
        self.close_word(buffer);
        buffer.push(' ');
        self.open_word(buffer, charset);
    }

    // bEncode encodes s using base64 encoding and writes it to buf (Go mime.WordEncoder.bEncode).
    fn b_encode(&self, buffer: &mut String, charset: &str, s: &[u8]) {
        use base64::Engine;
        let enc = base64::engine::general_purpose::STANDARD;
        // maxBase64Len = base64.StdEncoding.DecodedLen(maxContentLen) (padded: n / 4 * 3)
        const MAX_BASE64_LEN: usize = MAX_CONTENT_LEN / 4 * 3;
        // If the charset is not UTF-8 or if the content is short, do not bother splitting the encoded-word.
        if !charset.eq_ignore_ascii_case("utf-8") || s.len().div_ceil(3) * 4 <= MAX_CONTENT_LEN {
            buffer.push_str(&enc.encode(s));
            return;
        }
        let (mut current_len, mut last) = (0usize, 0usize);
        let mut i = 0usize;
        while i < s.len() {
            // Multi-byte characters must not be split across encoded-words.
            let rune_len = rune_len_at(s, i);
            if current_len + rune_len <= MAX_BASE64_LEN {
                current_len += rune_len;
            } else {
                buffer.push_str(&enc.encode(&s[last..i]));
                self.split_word(buffer, charset);
                last = i;
                current_len = rune_len;
            }
            i += rune_len;
        }
        buffer.push_str(&enc.encode(&s[last..]));
    }

    // qEncode encodes s using Q encoding and writes it to buf. It splits the encoded-words when necessary.
    fn q_encode(&self, buffer: &mut String, charset: &str, s: &[u8]) {
        // We only split encoded-words when the charset is UTF-8.
        if !charset.eq_ignore_ascii_case("utf-8") {
            for &b in s {
                write_q_string(buffer, b);
            }
            return;
        }
        let mut current_len = 0usize;
        let mut i = 0usize;
        while i < s.len() {
            let b = s[i];
            let (rune_len, enc_len);
            if (b' '..=b'~').contains(&b) && b != b'=' && b != b'?' && b != b'_' {
                rune_len = 1;
                enc_len = 1;
            } else {
                rune_len = rune_len_at(s, i);
                enc_len = 3 * rune_len;
            }
            if current_len + enc_len > MAX_CONTENT_LEN {
                self.split_word(buffer, charset);
                current_len = 0;
            }
            for &b in &s[i..i + rune_len] {
                write_q_string(buffer, b);
            }
            current_len += enc_len;
            i += rune_len;
        }
    }
}

// goStringBytes reverses msgp::GoStringFromBytes (the same algorithm as msgp::GoStringToBytes).
fn go_string_bytes(text: &str) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(text.len());
    let mut it = text.chars().peekable();
    let mut buffer = [0u8; 4];
    while let Some(c) = it.next() {
        if c != '\u{FDD0}' {
            out.extend_from_slice(c.encode_utf8(&mut buffer).as_bytes());
            continue;
        }
        match it.peek().copied() {
            Some('\u{FDD0}') => {
                it.next();
                out.extend_from_slice(c.encode_utf8(&mut buffer).as_bytes());
            }
            Some(n) if (0xF780..=0xF7FF).contains(&(n as u32)) => {
                it.next();
                out.push((n as u32 - 0xF700) as u8);
            }
            _ => out.extend_from_slice(c.encode_utf8(&mut buffer).as_bytes()),
        }
    }
    out
}

// runeLenAt is the width utf8.DecodeRuneInString reports at s[i..]: 1 for an invalid encoding.
fn rune_len_at(s: &[u8], i: usize) -> usize {
    let chunk = &s[i..(i + 4).min(s.len())];
    match std::str::from_utf8(chunk) {
        Ok(state) => state.chars().next().map_or(1, char::len_utf8),
        Err(e) if e.valid_up_to() > 0 => std::str::from_utf8(&chunk[..e.valid_up_to()]).unwrap().chars().next().map_or(1, char::len_utf8),
        Err(_) => 1,
    }
}

fn write_q_string(buffer: &mut String, byte: u8) {
    if byte == b' ' {
        buffer.push('_');
    } else if (b' '..=b'~').contains(&byte) && byte != b'=' && byte != b'?' && byte != b'_' {
        buffer.push(byte as char);
    } else {
        buffer.push_str(&format!("={byte:02X}"));
    }
}

// needsEncoding reports whether s contains characters that require encoding.
fn needs_encoding(s: &[u8]) -> bool {
    s.iter().any(|&b| !(b' '..=b'~').contains(&b) && b != b'\t')
}
