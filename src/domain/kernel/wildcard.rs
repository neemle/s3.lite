//! silo-pkg shim `wildcard` (owner: G5) -- github.com/pgsty/silo-pkg/v3/wildcard
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

/// MatchSimple - finds whether the text matches/satisfies the pattern string.
/// supports '*' wildcard in the pattern and ? for single characters.
/// Unlike Match, reaching '?' after name is exhausted accepts the rest of the
/// pattern. For example, both "a?" and "a?b" match "a".
pub fn MatchSimple(pattern: &str, name: &str) -> bool {
    if pattern.is_empty() {
        return name == pattern;
    }
    if pattern == "*" {
        return true;
    }
    deepMatchRune(name, pattern, true)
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
    // Do an extended wildcard '*' and '?' match.
    deepMatchRune(name, pattern, false)
}

/// Has returns true if the input pattern has a wildcard (pattern).
pub fn Has(pattern: &str) -> bool {
    pattern.contains(|c| c == '*' || c == '?')
}

/// Keep one backtracking point instead of recursively exploring both
/// alternatives for every '*'. Like Go, '?' consumes one BYTE (not one rune).
pub fn deepMatchRune(str_: &str, pattern: &str, simple: bool) -> bool {
    let str_ = str_.as_bytes();
    let pattern = pattern.as_bytes();
    let (mut s, mut p) = (0usize, 0usize);
    // Position of the '*' to resume from, and how much of str it has consumed.
    let (mut star, mut mark): (isize, usize) = (-1, 0);
    while s < str_.len() || p < pattern.len() {
        if p < pattern.len() {
            match pattern[p] {
                b'*' => {
                    star = p as isize;
                    mark = s;
                    p += 1;
                    if p == pattern.len() {
                        return true;
                    }
                    if simple {
                        // Before a later '*' replaces this one, check whether its
                        // star-free segment can reach '?' with the name exhausted.
                        let mut end = p;
                        while end < pattern.len() && pattern[end] != b'*' && end - p <= str_.len() - s {
                            if pattern[end] == b'?' && matchFixedSuffix(&str_[s..], &pattern[p..end]) {
                                return true;
                            }
                            end += 1;
                        }
                    }
                    continue;
                }
                b'?' => {
                    if simple && s == str_.len() {
                        return true;
                    }
                    if s < str_.len() {
                        s += 1;
                        p += 1;
                        continue;
                    }
                }
                c => {
                    if s < str_.len() && c == str_[s] {
                        s += 1;
                        p += 1;
                        continue;
                    }
                }
            }
        }
        if star < 0 {
            return false;
        }
        // Let the last '*' swallow one more byte and retry from there.
        mark += 1;
        if mark > str_.len() {
            return false;
        }
        s = mark;
        p = star as usize + 1;
    }
    true
}

/// matchFixedSuffix checks a star-free pattern already known to fit in str.
fn matchFixedSuffix(str_: &[u8], pattern: &[u8]) -> bool {
    let str_ = &str_[str_.len() - pattern.len()..];
    for i in (0..pattern.len()).rev() {
        if pattern[i] != b'?' && pattern[i] != str_[i] {
            return false;
        }
    }
    true
}

/// MatchAsPatternPrefix matches text as a prefix of the given pattern. Pattern may contain
/// "*" and "?" wildcards.
pub fn MatchAsPatternPrefix(pattern: &str, text: &str) -> bool {
    let p = pattern.as_bytes();
    let t = text.as_bytes();
    let mut i = 0;
    while i < t.len() && i < p.len() {
        if p[i] == b'*' {
            return true;
        }
        if p[i] == b'?' {
            i += 1;
            continue;
        }
        if p[i] != t[i] {
            return false;
        }
        i += 1;
    }
    t.len() <= p.len()
}
