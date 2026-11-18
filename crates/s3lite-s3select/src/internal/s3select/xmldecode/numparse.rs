//! The two strconv conversions encoding/xml applies to element text (`copyValue`): ParseBool and ParseUint(s, 10, 64), with Go's
//! error texts, and the strconv.Quote those texts use.
use anyhow::{anyhow, Result};

/// strconv.Quote of a string.
pub(super) fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{7}' => out.push_str("\\a"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{b}' => out.push_str("\\v"),
            character if (character as u32) < 0x20 || character as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", character as u32)),
            character if character.is_control() => out.push_str(&format!("\\u{:04x}", character as u32)),
            character => out.push(character),
        }
    }
    out.push('"');
    out
}

/// strconv.ParseBool
pub(super) fn parse_bool(text: &str) -> Result<bool> {
    match text {
        "1" | "t" | "T" | "TRUE" | "true" | "True" => Ok(true),
        "0" | "f" | "F" | "FALSE" | "false" | "False" => Ok(false),
        _ => Err(anyhow!("strconv.ParseBool: parsing {}: invalid syntax", quote(text))),
    }
}

/// strconv.ParseUint(s, 10, 64): an overflow is reported where it happens, before a bad character further on.
pub(super) fn parse_uint64(text: &str) -> Result<u64> {
    let syntax = || anyhow!("strconv.ParseUint: parsing {}: invalid syntax", quote(text));
    if text.is_empty() {
        return Err(syntax());
    }
    let mut n: u64 = 0;
    for character in text.chars() {
        let digit = character.to_digit(10).filter(|_| character.is_ascii_digit()).ok_or_else(syntax)? as u64;
        n = match n.checked_mul(10).and_then(|product| product.checked_add(digit)) {
            Some(product) => product,
            None => return Err(anyhow!("strconv.ParseUint: parsing {}: value out of range", quote(text))),
        };
    }
    Ok(n)
}
