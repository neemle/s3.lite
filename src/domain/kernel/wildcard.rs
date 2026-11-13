//! silo-pkg shim `wildcard` (owner: G5) -- github.com/pgsty/silo-pkg/v3/wildcard
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use crate::prelude::*;

/// MatchSimple - finds whether the text matches/satisfies the pattern string.
/// supports only '*' wildcard in the pattern.
/// considers a file system path as a flat name space.
pub fn MatchSimple(pattern: &str, name: &str) -> bool {
    if pattern.is_empty() {
        return name == pattern;
    }
    if pattern == "*" {
        return true;
    }
    // Does only wildcard '*' match.
    let n: Vec<char> = name.chars().collect();
    let p: Vec<char> = pattern.chars().collect();
    deepMatchRune(&n, &p, true)
}

/// Match - finds whether the text matches/satisfies the pattern string.
/// supports  '*' and '?' wildcards in the pattern string.
/// unlike path.Match(), considers a path as a flat name space while matching the pattern.
pub fn Match(pattern: &str, name: &str) -> bool {
    if pattern.is_empty() {
        return name == pattern;
    }
    if pattern == "*" {
        return true;
    }
    // Does extended wildcard '*' and '?' match.
    let n: Vec<char> = name.chars().collect();
    let p: Vec<char> = pattern.chars().collect();
    deepMatchRune(&n, &p, false)
}

pub fn deepMatchRune(str_: &[char], pattern: &[char], simple: bool) -> bool {
    let mut str_ = str_;
    let mut pattern = pattern;
    while !pattern.is_empty() {
        match pattern[0] {
            '?' if !simple => {
                if str_.is_empty() {
                    return false;
                }
            }
            '*' => {
                return deepMatchRune(str_, &pattern[1..], simple)
                    || (!str_.is_empty() && deepMatchRune(&str_[1..], pattern, simple));
            }
            c => {
                if str_.is_empty() || str_[0] != c {
                    return false;
                }
            }
        }
        str_ = &str_[1..];
        pattern = &pattern[1..];
    }
    str_.is_empty() && pattern.is_empty()
}

/// MatchAsPatternPrefix matches text as a prefix of the pattern. Pattern may contain
/// "*" and "?" wildcards.
pub fn MatchAsPatternPrefix(pattern: &str, text: &str) -> bool {
    let p = pattern.as_bytes();
    let t = text.as_bytes();
    let mut i = 0;
    while i < t.len() && i < p.len() {
        match p[i] {
            b'*' => return true,
            b'?' => {}
            c => {
                if c != t[i] {
                    return false;
                }
            }
        }
        i += 1;
    }
    t.len() <= p.len()
}
