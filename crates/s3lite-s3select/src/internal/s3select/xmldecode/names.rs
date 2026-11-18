//! XML name rules of encoding/xml (isName, isNameByte, isInCharacterRange).
use super::tables::{FIRST, SECOND};

/// unicode.Is for the Range16-only tables of xml.go.
fn in_table(table: &[(u16, u16, u16)], character: char) -> bool {
    let code = character as u32;
    if code > 0xFFFF {
        return false;
    }
    table.iter().any(|&(lo, hi, stride)| code >= lo as u32 && code <= hi as u32 && (code - lo as u32).is_multiple_of(stride as u32))
}

pub(super) fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b':' || byte == b'.' || byte == b'-'
}

/// isName: the bytes must be valid UTF-8 (a RuneError of size 1 is not a name) and follow the XML name production.
pub(super) fn is_name(bytes: &[u8]) -> bool {
    let Ok(state) = std::str::from_utf8(bytes) else { return false };
    let mut it = state.chars();
    match it.next() {
        Some(character) if in_table(FIRST, character) => {}
        _ => return false,
    }
    it.all(|character| in_table(FIRST, character) || in_table(SECOND, character))
}

/// isInCharacterRange: the Char production of the XML specification.
pub(super) fn is_in_character_range(code: u32) -> bool {
    code == 0x09 || code == 0x0A || code == 0x0D || (0x20..=0xD7FF).contains(&code) || (0xE000..=0xFFFD).contains(&code) || (0x10000..=0x10FFFF).contains(&code)
}
