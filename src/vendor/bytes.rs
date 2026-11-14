//! vendor shim `bytes` (owner: G1) -- Go `bytes` package.
//!
//! The bulk (Buffer, Reader, Equal, Compare, TrimSpace, Split, ...) lives in `vendor::bytes_pkg`
//! (same Go package, two import spellings in the ported code); this file re-exports it and adds
//! the few functions that file lacks.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

pub use super::bytes_pkg::*;

/// Repeat returns a new byte slice consisting of count copies of b.
pub fn Repeat(b: &[u8], count: usize) -> Vec<u8> {
    b.repeat(count)
}

/// Count counts the number of non-overlapping instances of sep in s. If sep is empty, Count
/// returns 1 + the number of UTF-8-encoded code points in s.
pub fn Count(s: &[u8], sep: &[u8]) -> i64 {
    if sep.is_empty() {
        return String::from_utf8_lossy(s).chars().count() as i64 + 1;
    }
    let mut n = 0;
    let mut i = 0;
    while i + sep.len() <= s.len() {
        if &s[i..i + sep.len()] == sep {
            n += 1;
            i += sep.len();
        } else {
            i += 1;
        }
    }
    n
}

/// LastIndex returns the index of the last instance of sep in s, or -1 if sep is not present in s.
pub fn LastIndex(s: &[u8], sep: &[u8]) -> i64 {
    if sep.len() > s.len() {
        return -1;
    }
    let mut i = s.len() - sep.len();
    loop {
        if &s[i..i + sep.len()] == sep {
            return i as i64;
        }
        if i == 0 {
            return -1;
        }
        i -= 1;
    }
}

/// LastIndexByte returns the index of the last instance of c in s, or -1 if c is not present in s.
pub fn LastIndexByte(s: &[u8], c: u8) -> i64 {
    match s.iter().rposition(|b| *b == c) {
        Some(i) => i as i64,
        None => -1,
    }
}

/// ContainsAny reports whether any of the UTF-8-encoded code points in chars are within b.
pub fn ContainsAny(b: &[u8], chars: &str) -> bool {
    String::from_utf8_lossy(b).chars().any(|c| chars.contains(c))
}

/// ContainsRune reports whether the rune is contained in the UTF-8-encoded byte slice b.
pub fn ContainsRune(b: &[u8], r: char) -> bool {
    String::from_utf8_lossy(b).contains(r)
}

/// ContainsByte (not in Go's API surface before 1.x, handy for IndexByte >= 0).
pub fn ContainsByte(b: &[u8], c: u8) -> bool {
    b.contains(&c)
}

/// EqualFold reports whether s and t, interpreted as UTF-8 strings, are equal under simple Unicode case-folding.
pub fn EqualFold(s: &[u8], t: &[u8]) -> bool {
    String::from_utf8_lossy(s).to_lowercase() == String::from_utf8_lossy(t).to_lowercase()
}

/// Cut slices s around the first instance of sep, returning the text before and after sep.
/// The found result reports whether sep appears in s.
pub fn Cut<'a>(s: &'a [u8], sep: &[u8]) -> (&'a [u8], &'a [u8], bool) {
    if sep.is_empty() {
        return (&s[..0], s, true);
    }
    if s.len() >= sep.len() {
        for i in 0..=(s.len() - sep.len()) {
            if &s[i..i + sep.len()] == sep {
                return (&s[..i], &s[i + sep.len()..], true);
            }
        }
    }
    (s, &s[s.len()..], false)
}

/// Trim returns a subslice of s by slicing off all leading and trailing UTF-8-encoded code points contained in cutset.
pub fn Trim<'a>(s: &'a [u8], cutset: &str) -> &'a [u8] {
    TrimRight(TrimLeft(s, cutset), cutset)
}

/// TrimLeft returns a subslice of s by slicing off all leading UTF-8-encoded code points contained in cutset.
pub fn TrimLeft<'a>(s: &'a [u8], cutset: &str) -> &'a [u8] {
    let mut i = 0;
    while i < s.len() {
        // decode one char
        let (c, w) = decode_rune(&s[i..]);
        if !cutset.contains(c) {
            break;
        }
        i += w;
    }
    &s[i..]
}

/// TrimRight returns a subslice of s by slicing off all trailing UTF-8-encoded code points contained in cutset.
pub fn TrimRight<'a>(s: &'a [u8], cutset: &str) -> &'a [u8] {
    let mut end = s.len();
    while end > 0 {
        // find start of the last char
        let mut st = end - 1;
        while st > 0 && (s[st] & 0xC0) == 0x80 {
            st -= 1;
        }
        let (c, _) = decode_rune(&s[st..end]);
        if !cutset.contains(c) {
            break;
        }
        end = st;
    }
    &s[..end]
}

/// TrimFunc returns a subslice of s by slicing off all leading and trailing code points c satisfying f(c).
pub fn TrimFunc<'a>(s: &'a [u8], f: impl Fn(char) -> bool) -> &'a [u8] {
    let mut start = 0;
    while start < s.len() {
        let (c, w) = decode_rune(&s[start..]);
        if !f(c) {
            break;
        }
        start += w;
    }
    let mut end = s.len();
    while end > start {
        let mut st = end - 1;
        while st > start && (s[st] & 0xC0) == 0x80 {
            st -= 1;
        }
        let (c, _) = decode_rune(&s[st..end]);
        if !f(c) {
            break;
        }
        end = st;
    }
    &s[start..end]
}

/// Fields splits the slice s around each instance of one or more consecutive white space characters.
pub fn Fields(s: &[u8]) -> Vec<Vec<u8>> {
    s.split(|b| matches!(*b, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r'))
        .filter(|p| !p.is_empty())
        .map(|p| p.to_vec())
        .collect()
}

/// Replace returns a copy of the slice s with the first n non-overlapping instances of old replaced by new.
/// If n < 0, there is no limit on the number of replacements.
pub fn Replace(s: &[u8], old: &[u8], new: &[u8], n: i64) -> Vec<u8> {
    if old.is_empty() || n == 0 {
        return s.to_vec();
    }
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    let mut done = 0;
    while i < s.len() {
        if (n < 0 || done < n) && i + old.len() <= s.len() && &s[i..i + old.len()] == old {
            out.extend_from_slice(new);
            i += old.len();
            done += 1;
        } else {
            out.push(s[i]);
            i += 1;
        }
    }
    out
}

/// ReplaceAll returns a copy of the slice s with all non-overlapping instances of old replaced by new.
pub fn ReplaceAll(s: &[u8], old: &[u8], new: &[u8]) -> Vec<u8> {
    Replace(s, old, new, -1)
}

/// Runes interprets s as a sequence of UTF-8-encoded code points.
pub fn Runes(s: &[u8]) -> Vec<char> {
    String::from_utf8_lossy(s).chars().collect()
}

fn decode_rune(s: &[u8]) -> (char, usize) {
    let w = match s[0] {
        0..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        _ => 1,
    };
    let w = std::cmp::min(w, s.len());
    match std::str::from_utf8(&s[..w]) {
        Ok(st) => (st.chars().next().unwrap_or('\u{FFFD}'), w),
        Err(_) => ('\u{FFFD}', 1),
    }
}
