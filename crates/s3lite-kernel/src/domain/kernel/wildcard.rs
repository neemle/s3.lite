//! pkg shim `wildcard` (owner: G5) -- pkg/wildcard
#![allow(unused, dead_code)] #![warn(unused_must_use)]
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
    pattern.contains(['*', '?'])
}

/// Outcome of consuming one pattern element in [`Matcher::step`].
enum Step {
    /// The element matched; keep going.
    Next,
    /// The whole match is decided.
    Done(bool),
    /// The element did not match; fall back to the last '*'.
    Backtrack,
}

/// Cursor state of the single-backtracking-point wildcard matcher.
struct Matcher<'a> {
    str_: &'a [u8],
    pattern: &'a [u8],
    simple: bool,
    s: usize,
    p: usize,
    /// Position of the '*' to resume from, if any.
    star: Option<usize>,
    /// How much of str the last '*' has consumed.
    mark: usize,
}

impl Matcher<'_> {
    fn step(&mut self) -> Step {
        let Some(&c) = self.pattern.get(self.p) else {
            return Step::Backtrack;
        };
        match c {
            b'*' => self.step_star(),
            b'?' if self.simple && self.s == self.str_.len() => Step::Done(true),
            b'?' if self.s < self.str_.len() => self.advance(),
            b'?' => Step::Backtrack,
            c if self.str_.get(self.s) == Some(&c) => self.advance(),
            _ => Step::Backtrack,
        }
    }

    fn advance(&mut self) -> Step {
        self.s += 1;
        self.p += 1;
        Step::Next
    }

    fn step_star(&mut self) -> Step {
        self.star = Some(self.p);
        self.mark = self.s;
        self.p += 1;
        if self.p == self.pattern.len() {
            return Step::Done(true);
        }
        if self.simple && self.segmentReachesQuestionAtEnd() {
            return Step::Done(true);
        }
        Step::Next
    }

    /// Before a later '*' replaces this one, check whether its star-free segment can reach '?'
    /// with the name exhausted.
    fn segmentReachesQuestionAtEnd(&self) -> bool {
        let rest = &self.str_[self.s..];
        let mut end = self.p;
        while end < self.pattern.len() && self.pattern[end] != b'*' && end - self.p <= rest.len() {
            if self.pattern[end] == b'?' && matchFixedSuffix(rest, &self.pattern[self.p..end]) {
                return true;
            }
            end += 1;
        }
        false
    }

    /// Let the last '*' swallow one more byte and retry from there; false when there is no way back.
    fn backtrack(&mut self) -> bool {
        let Some(star) = self.star else {
            return false;
        };
        self.mark += 1;
        if self.mark > self.str_.len() {
            return false;
        }
        self.s = self.mark;
        self.p = star + 1;
        true
    }
}

/// Keep one backtracking point instead of recursively exploring both
/// alternatives for every '*'. Like Go, '?' consumes one BYTE (not one rune).
pub fn deepMatchRune(str_: &str, pattern: &str, simple: bool) -> bool {
    let mut m = Matcher { str_: str_.as_bytes(), pattern: pattern.as_bytes(), simple, s: 0, p: 0, star: None, mark: 0 };
    while m.s < m.str_.len() || m.p < m.pattern.len() {
        match m.step() {
            Step::Next => {}
            Step::Done(result) => return result,
            Step::Backtrack if !m.backtrack() => return false,
            Step::Backtrack => {}
        }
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
