use std::fmt;
use anyhow::{Result, anyhow};
use std::sync::Arc;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use crate::pkg::go_ldap::constants_scope::RESULT_CODE_NAMES;
use crate::pkg::go_ldap::error::Error;

/// LDAPResultCodeMap - human readable names for result codes.
pub fn ldap_result_code_map(code: u16) -> Option<&'static str> {
    RESULT_CODE_NAMES.iter().find(|(entry_code, _)| *entry_code == code).map(|(_, name)| *name)
}

/// NewError - creates an LDAP error with the given code and underlying error.
pub fn new_error(result_code: u16, err: impl fmt::Display) -> anyhow::Error {
    anyhow::Error::new(Error { err: Some(err.to_string()), result_code: result_code, matched_dn: String::new() })
}

/// GetLDAPError - returns the *ldap.Error held in the error (if any).
pub fn get_ldap_error(err: &anyhow::Error) -> Option<&Error> {
    err.downcast_ref::<Error>()
}

/// IsErrorAnyOf - returns true if the given error is an LDAP error with any one of the given error codes.
pub fn is_error_any_of(err: &anyhow::Error, codes: &[u16]) -> bool {
    err.downcast_ref::<Error>()
        .is_some_and(|error| codes.contains(&error.result_code))
}

/// IsErrorWithCode - returns true if the given error is an LDAP error with the given error code.
pub fn is_error_with_code(err: &anyhow::Error, desired_result_code: u16) -> bool {
    is_error_any_of(err, &[desired_result_code])
}

// strings.EqualFold (Unicode simple folding approximated with lower/upper case mapping).
pub(super) fn go_equal_fold(left: &str, right: &str) -> bool {
    let (mut x, mut y) = (left.chars(), right.chars());
    loop {
        match (x.next(), y.next()) {
            (None, None) => return true,
            (Some(left_char), Some(right_char)) => {
                if left_char != right_char && fold_rune(left_char) != fold_rune(right_char) {
                    return false;
                }
            }
            _ => return false,
        }
    }
}

// foldRune returns the smallest rune for all runes in the same fold set (approximation of unicode.SimpleFold).
fn fold_rune(character: char) -> char {
    match character {
        '\u{212a}' => return 'K',
        '\u{17f}' => return 'S',
        _ => {}
    }
    let mut best = character;
    let lower: Vec<char> = character.to_lowercase().collect();
    if let [single] = lower[..] {
        best = best.min(single);
    }
    let upper: Vec<char> = character.to_uppercase().collect();
    if let [single] = upper[..] {
        best = best.min(single);
    }
    best
}

// foldString returns a folded string such that foldString(x) == foldString(y) is identical to bytes.EqualFold(x, y):
// ASCII is lower-cased, other runes map to the smallest rune of their fold set.
pub(super) fn fold_string(text: &str) -> String {
    text.chars().map(|character| if character.is_ascii() { character.to_ascii_lowercase() } else { fold_rune(character) }).collect()
}

/// needsBackslash - whether the byte at `i` of an `n` byte string is escaped with a backslash.
fn needs_backslash(byte: u8, i: usize, n: usize, is_value: bool) -> bool {
    let edge = (i == 0 && (byte == b' ' || byte == b'#')) || (i == n - 1 && byte == b' ');
    edge || matches!(byte, b'"' | b'+' | b',' | b';' | b'<' | b'>' | b'\\') || (!is_value && byte == b'=')
}

/// encodeString - escapes a value for use inside a DN string (go-ldap v3.4.15 dn.go: byte-wise, everything outside
/// ' '..='~' is hex escaped).
pub(super) fn encode_string(value: &str, is_value: bool) -> String {
    let mut out: Vec<u8> = Vec::with_capacity(value.len());
    let bytes = value.as_bytes();
    for (i, &byte) in bytes.iter().enumerate() {
        if needs_backslash(byte, i, bytes.len(), is_value) {
            out.push(b'\\');
            out.push(byte);
        } else if !(b' '..=b'~').contains(&byte) {
            out.extend_from_slice(format!("\\{:02x}", byte).as_bytes());
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).unwrap_or_default()
}

// EscapeDN escapes distinguished names as described in RFC4514. Characters in the set `"+,;<>\` are escaped by
/// prepending a backslash, which is also done for leading/trailing spaces or a leading `#`. Null bytes are replaced
/// with `\00`.
pub fn escape_dn(dn: &str) -> String {
    if dn.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    let n = dn.len();
    for (i, character) in dn.char_indices() {
        // Escape leading and trailing spaces
        if (i == 0 || i == n - 1) && character == ' ' {
            out.push('\\');
            out.push(character);
            continue;
        }
        // Escape leading '#'
        if i == 0 && character == '#' {
            out.push('\\');
            out.push(character);
            continue;
        }
        // Escape characters as defined in RFC4514
        match character {
            '"' | '+' | ',' | ';' | '<' | '>' | '\\' => {
                out.push('\\');
                out.push(character);
            }
            // Null byte may not be escaped by a leading backslash
            '\0' => out.push_str("\\00"),
            _ => out.push(character),
        }
    }
    out
}

/// EscapeFilter - escapes from the string all characters that have special meaning in an LDAP filter (RFC 4515).
pub fn escape_filter(filter: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(filter.len());
    for &byte in filter.as_bytes() {
        match byte {
            0 => out.push_str("\\00"),
            b'(' => out.push_str("\\28"),
            b')' => out.push_str("\\29"),
            b'*' => out.push_str("\\2a"),
            b'\\' => out.push_str("\\5c"),
            byte if byte >= 0x80 => {
                out.push('\\');
                out.push(HEX[(byte >> 4) as usize] as char);
                out.push(HEX[(byte & 0xf) as usize] as char);
            }
            byte => out.push(byte as char),
        }
    }
    out
}

pub(super) fn hexval(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

// fmt's %#U of a rune: "U+007A 'z'" (the character is only shown when printable).
fn fmt_sharp_u(character: char) -> String {
    if character.is_control() {
        format!("U+{:04X}", character as u32)
    } else {
        format!("U+{:04X} '{}'", character as u32, character)
    }
}

/// invalidHexByte - the hex.InvalidByteError text of a byte.
fn invalid_hex_byte(byte: u8) -> String {
    format!("encoding/hex: invalid byte: {}", fmt_sharp_u(byte as char))
}

// hexByte - the byte of two hex digits, or the hex.InvalidByteError text of the first bad one.
pub(super) fn hex_byte(high_char: u8, byte: u8) -> std::result::Result<u8, String> {
    match (hexval(high_char), hexval(byte)) {
        (Some(high), Some(low)) => Ok((high << 4) | low),
        (None, _) => Err(invalid_hex_byte(high_char)),
        (_, None) => Err(invalid_hex_byte(byte)),
    }
}

// hexDecode - hex.DecodeString: an odd length is reported after checking the bytes that are there.
fn hex_decode(data: &str) -> std::result::Result<Vec<u8>, String> {
    let mut raw = Vec::with_capacity(data.len() / 2);
    for pair in data.as_bytes().chunks(2) {
        let &[high, low] = pair else {
            return Err(match hexval(pair[0]) {
                None => invalid_hex_byte(pair[0]),
                Some(_) => "encoding/hex: odd length hex string".to_string(),
            });
        };
        raw.push(hex_byte(high, low)?);
    }
    Ok(raw)
}

// berHeader - (start, length) of the content of a minimal BER value: identifier (1 byte, low tags only), length
// (short or long form), content.
fn ber_header(raw: &[u8]) -> Result<(usize, usize)> {
    let first = raw[1];
    if first & 0x80 == 0 {
        return Ok((2, first as usize));
    }
    let nb = (first & 0x7f) as usize;
    if nb == 0 || nb > 4 || 2 + nb > raw.len() {
        return Err(anyhow!("failed to decode BER encoding: invalid length"));
    }
    let len = raw[2..2 + nb].iter().fold(0usize, |accumulated, byte| (accumulated << 8) | *byte as usize);
    Ok((2 + nb, len))
}

/// Decodes the hex data of a "#<hex>" (BER encoded) attribute value and returns the packet's data as string.
pub(super) fn decode_ber_value(data: &str) -> Result<String> {
    let raw = hex_decode(data).map_err(|error| anyhow!("failed to decode BER encoding: {}", error))?;
    if raw.len() < 2 {
        return Err(anyhow!("failed to decode BER encoding: unexpected EOF"));
    }
    let (i, len) = ber_header(&raw)?;
    if i + len > raw.len() {
        return Err(anyhow!("failed to decode BER encoding: unexpected EOF"));
    }
    if i + len != raw.len() {
        return Err(anyhow!("failed to decode BER encoding: trailing bytes after value"));
    }
    Ok(String::from_utf8_lossy(&raw[i..i + len]).into_owned())
}

// stripLeadingAndTrailingSpaces: strings.Trim(inVal, " ") that keeps an escaped trailing space.
pub(super) fn strip_leading_and_trailing_spaces(in_val: &str) -> String {
    let no_spaces = in_val.trim_matches(' ');
    let mut out = no_spaces.to_string();
    if !no_spaces.is_empty() && in_val.ends_with(' ') {
        let backslashes = no_spaces.bytes().rev().take_while(|byte| *byte == b'\\').count();
        if backslashes % 2 == 1 {
            out.push(' ');
        }
    }
    out
}
