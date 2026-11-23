//! Slash-separated path helpers shared by every layer that builds object and config paths (relocated from
//! `cmd::object_api_utils`, relocation step R9/R12 of the W3 plan). Behaviour is that of Go `path.Join` with the object
//! store's twist: the trailing slash of the last element is kept.
#![warn(unused_must_use)]
use super::objnames::{SLASH_SEPARATOR, SLASH_SEPARATOR_CHAR};
use super::pathx;

// pathJoin - like path.Join() but retains trailing SlashSeparator of the last element
pub fn path_join(element: &[&str]) -> String {
    let trailing_slash = element.last().is_some_and(|last| has_suffix_byte(last, SLASH_SEPARATOR_CHAR));
    let non_empty: Vec<&str> = element.iter().copied().filter(|part| !part.is_empty()).collect();
    let cleaned = pathx::clean(&non_empty.join(SLASH_SEPARATOR));
    if trailing_slash { cleaned + SLASH_SEPARATOR } else { cleaned }
}

// hasSuffixByte returns true if the last byte of s is 'suffix'
pub fn has_suffix_byte(text: &str, suffix: u8) -> bool {
    text.as_bytes().last() == Some(&suffix)
}

// getkeyeparator - returns the separator to be used for
// persisting on drive.
pub fn get_key_separator() -> String {
    ":".to_string()
}

// pathsJoinPrefix - like pathJoin retains trailing SlashSeparator
// for all elements, prepends them with 'prefix' respectively.
pub fn paths_join_prefix(prefix: &str, element: &[&str]) -> Vec<String> {
    element.iter().map(|part| path_join(&[prefix, part])).collect()
}
