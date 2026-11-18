//! The two strconv conversions encoding/xml applies to element text (`copyValue`): ParseBool and ParseUint(s, 10, 64), with Go's
//! error texts, and the strconv.Quote those texts use.
use anyhow::{anyhow, Result};

/// strconv.Quote of a string.
pub(super) fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{7}' => out.push_str("\\a"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{b}' => out.push_str("\\v"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", c as u32)),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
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
    for c in text.chars() {
        let d = c.to_digit(10).filter(|_| c.is_ascii_digit()).ok_or_else(syntax)? as u64;
        n = match n.checked_mul(10).and_then(|v| v.checked_add(d)) {
            Some(v) => v,
            None => return Err(anyhow!("strconv.ParseUint: parsing {}: value out of range", quote(text))),
        };
    }
    Ok(n)
}
