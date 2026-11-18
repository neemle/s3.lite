//! Percent escaping per URL component (the sets of Go `net/url`) on the `percent-encoding` crate.
//!
//! `s3_escape` is the one query escaping of the S3 wire: SigV4 canonical query strings, presigned URLs and redirects use
//! it (unreserved characters only, space as `+`; SigV4 callers turn `+` into `%20`). `form_urlencoded` is NOT used for
//! it because it leaves `*` unescaped.
#![warn(unused_must_use)]
use anyhow::Result;
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use std::fmt;

const UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');
const SEGMENT: &AsciiSet = &UNRESERVED.remove(b'$').remove(b'&').remove(b'+').remove(b'=').remove(b':').remove(b'@');
const PATH: &AsciiSet = &SEGMENT.remove(b',').remove(b'/').remove(b';');
const USERINFO: &AsciiSet = &UNRESERVED.remove(b'$').remove(b'&').remove(b'+').remove(b',').remove(b';').remove(b'=');
const FRAGMENT: &AsciiSet = &PATH.remove(b'?').remove(b'!').remove(b'(').remove(b')').remove(b'*');
const HOST: &AsciiSet = &USERINFO.remove(b'!').remove(b'\'').remove(b'(').remove(b')').remove(b'*').remove(b':')
    .remove(b'[').remove(b']').remove(b'<').remove(b'>').remove(b'"');

/// The URL component an escape or unescape applies to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Path,
    Segment,
    Host,
    Zone,
    UserPassword,
    Query,
    Fragment,
}

/// url.EscapeError: a malformed `%xx` escape; the field holds the offending text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EscapeError(pub String);

impl fmt::Display for EscapeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid URL escape {:?}", self.0)
    }
}

impl std::error::Error for EscapeError {}

fn set_of(mode: Mode) -> &'static AsciiSet {
    match mode {
        Mode::Path => PATH,
        Mode::Segment => SEGMENT,
        Mode::Host | Mode::Zone => HOST,
        Mode::UserPassword => USERINFO,
        Mode::Query => UNRESERVED,
        Mode::Fragment => FRAGMENT,
    }
}

/// Escapes `s` for the component `mode` (a space becomes `+` in `Mode::Query` only).
pub fn escape(text: &str, mode: Mode) -> String {
    let set = set_of(mode);
    if mode != Mode::Query {
        return utf8_percent_encode(text, set).to_string();
    }
    text.split(' ').map(|part| utf8_percent_encode(part, set).to_string()).collect::<Vec<_>>().join("+")
}

/// Whether `c` must be escaped in the component `mode`.
pub(crate) fn should_escape(byte: u8, mode: Mode) -> bool {
    byte >= 0x80 || !byte.is_ascii_graphic() || escape(&(byte as char).to_string(), mode) != (byte as char).to_string()
}

fn host_char_ok(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-_.~!$&'()*+,;=:[]<>\"".contains(&byte)
}

fn esc_err(text: &str) -> EscapeError {
    EscapeError(text.chars().take(3).collect())
}

fn hex_value(bytes: &[u8]) -> Option<u8> {
    let high = (bytes[0] as char).to_digit(16)?;
    let low = (bytes[1] as char).to_digit(16)?;
    Some((high * 16 + low) as u8)
}

fn percent_ok(text: &str, i: usize, mode: Mode) -> Result<(), EscapeError> {
    let decoded = text.as_bytes().get(i + 1..i + 3).and_then(hex_value).ok_or_else(|| esc_err(&text[i..]))?;
    let lit = &text[i..i + 3];
    // RFC 3986: %-encoding in a host is for non-ASCII bytes only (and "%25" introducing a zone).
    let bad = match mode {
        Mode::Host => decoded < 0x80 && lit != "%25",
        Mode::Zone => lit != "%25" && decoded != b' ' && !host_char_ok(decoded),
        _ => false,
    };
    if bad { Err(esc_err(lit)) } else { Ok(()) }
}

fn check_escapes(text: &str, mode: Mode) -> Result<(), EscapeError> {
    let bytes = text.as_bytes();
    let host = matches!(mode, Mode::Host | Mode::Zone);
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            percent_ok(text, i, mode)?;
            i += 3;
            continue;
        }
        if host && bytes[i] < 0x80 && !host_char_ok(bytes[i]) {
            return Err(esc_err(&text[i..i + 1]));
        }
        i += 1;
    }
    Ok(())
}

/// Unescapes `s` for the component `mode`; a malformed escape is an error (`+` is a space in `Mode::Query` only).
pub fn unescape(text: &str, mode: Mode) -> Result<String, EscapeError> {
    check_escapes(text, mode)?;
    if mode == Mode::Query && text.contains('+') {
        return Ok(percent_decode_str(&text.replace('+', " ")).decode_utf8_lossy().into_owned());
    }
    Ok(percent_decode_str(text).decode_utf8_lossy().into_owned())
}

/// url.QueryEscape (the S3 query escaping, see the module doc).
pub fn s3_escape(text: &str) -> String {
    escape(text, Mode::Query)
}

/// url.QueryUnescape.
pub fn query_unescape(text: &str) -> Result<String> {
    Ok(unescape(text, Mode::Query)?)
}

/// url.PathUnescape.
pub fn path_unescape(text: &str) -> Result<String> {
    Ok(unescape(text, Mode::Segment)?)
}

/// url.QueryEscape.
pub fn query_escape(text: &str) -> String {
    s3_escape(text)
}

/// url.PathEscape.
pub fn path_escape(text: &str) -> String {
    escape(text, Mode::Segment)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_escape_matches_go() {
        assert_eq!(s3_escape("a b/c?d=e&f~g-h_i.j*"), "a+b%2Fc%3Fd%3De%26f~g-h_i.j%2A");
        assert_eq!(s3_escape("\u{e9}"), "%C3%A9");
        assert_eq!(path_escape("a b/c?d=e&f$+:@"), "a%20b%2Fc%3Fd=e&f$+:@");
    }

    #[test]
    fn unescape_is_strict() {
        assert_eq!(query_unescape("a%20b+c%2F").unwrap(), "a b c/");
        assert_eq!(path_unescape("a%20b+c%2f").unwrap(), "a b+c/");
        assert_eq!(path_unescape("100%").unwrap_err().to_string(), "invalid URL escape \"%\"");
        assert_eq!(query_unescape("ab%g1cd").unwrap_err().to_string(), "invalid URL escape \"%g1\"");
        assert!(unescape("a b", Mode::Host).is_err());
    }
}
