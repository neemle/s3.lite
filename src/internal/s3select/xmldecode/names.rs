//! XML name rules of encoding/xml (isName, isNameByte, isInCharacterRange).
use super::tables::{FIRST, SECOND};

/// unicode.Is for the Range16-only tables of xml.go.
fn in_table(t: &[(u16, u16, u16)], c: char) -> bool {
    let r = c as u32;
    if r > 0xFFFF {
        return false;
    }
    t.iter().any(|&(lo, hi, stride)| r >= lo as u32 && r <= hi as u32 && (r - lo as u32) % stride as u32 == 0)
}

pub(super) fn isNameByte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b':' || c == b'.' || c == b'-'
}

/// isName: the bytes must be valid UTF-8 (a RuneError of size 1 is not a name) and follow the XML name production.
pub(super) fn isName(s: &[u8]) -> bool {
    let st = match std::str::from_utf8(s) {
        Ok(st) => st,
        Err(_) => return false,
    };
    let mut it = st.chars();
    match it.next() {
        Some(c) if in_table(FIRST, c) => {}
        _ => return false,
    }
    it.all(|c| in_table(FIRST, c) || in_table(SECOND, c))
}

/// isInCharacterRange: the Char production of the XML specification.
pub(super) fn isInCharacterRange(r: u32) -> bool {
    r == 0x09 || r == 0x0A || r == 0x0D || (0x20..=0xD7FF).contains(&r) || (0xE000..=0xFFFD).contains(&r) || (0x10000..=0x10FFFF).contains(&r)
}
