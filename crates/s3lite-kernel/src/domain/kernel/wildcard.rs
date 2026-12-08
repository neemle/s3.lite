//! pkg shim `wildcard` (owner: G5) -- pkg/wildcard
#![warn(unused_must_use)]

/// MatchSimple - finds whether the text matches/satisfies the pattern string.
/// supports '*' wildcard in the pattern and ? for single characters.
/// Unlike Match, reaching '?' after name is exhausted accepts the rest of the
/// pattern. For example, both "a?" and "a?b" match "a".
pub fn match_simple(pattern: &str, name: &str) -> bool {
    if pattern.is_empty() {
        return name == pattern;
    }
    if pattern == "*" {
        return true;
    }
    deep_match_rune(name, pattern, true)
}

/// Match - finds whether the text matches/satisfies the pattern string.
/// supports  '*' and '?' wildcards in the pattern string.
/// unlike path.Match(), considers a path as a flat name space while matching the pattern.
pub fn match_(pattern: &str, name: &str) -> bool {
    if pattern.is_empty() {
        return name == pattern;
    }
    if pattern == "*" {
        return true;
    }
    // Do an extended wildcard '*' and '?' match.
    deep_match_rune(name, pattern, false)
}

/// Has returns true if the input pattern has a wildcard (pattern).
pub fn has(pattern: &str) -> bool {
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
    string_position: usize,
    pattern_position: usize,
    /// Position of the '*' to resume from, if any.
    star: Option<usize>,
    /// How much of str the last '*' has consumed.
    mark: usize,
}

impl Matcher<'_> {
    fn step(&mut self) -> Step {
        let Some(&pattern_byte) = self.pattern.get(self.pattern_position) else {
            return Step::Backtrack;
        };
        match pattern_byte {
            b'*' => self.step_star(),
            b'?' if self.simple && self.string_position == self.str_.len() => Step::Done(true),
            b'?' if self.string_position < self.str_.len() => self.advance(),
            b'?' => Step::Backtrack,
            pattern_byte if self.str_.get(self.string_position) == Some(&pattern_byte) => self.advance(),
            _ => Step::Backtrack,
        }
    }

    fn advance(&mut self) -> Step {
        self.string_position += 1;
        self.pattern_position += 1;
        Step::Next
    }

    fn step_star(&mut self) -> Step {
        self.star = Some(self.pattern_position);
        self.mark = self.string_position;
        self.pattern_position += 1;
        if self.pattern_position == self.pattern.len() {
            return Step::Done(true);
        }
        if self.simple && self.segment_reaches_question_at_end() {
            return Step::Done(true);
        }
        Step::Next
    }

    /// Before a later '*' replaces this one, check whether its star-free segment can reach '?'
    /// with the name exhausted.
    fn segment_reaches_question_at_end(&self) -> bool {
        let rest = &self.str_[self.string_position..];
        let mut end = self.pattern_position;
        while end < self.pattern.len() && self.pattern[end] != b'*' && end - self.pattern_position <= rest.len() {
            if self.pattern[end] == b'?' && match_fixed_suffix(rest, &self.pattern[self.pattern_position..end]) {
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
        self.string_position = self.mark;
        self.pattern_position = star + 1;
        true
    }
}

/// Keep one backtracking point instead of recursively exploring both alternatives for every '*'.
/// Like the reference, '?' consumes one BYTE (not one rune).
pub(crate) fn deep_match_rune(str_: &str, pattern: &str, simple: bool) -> bool {
    let mut matcher = Matcher { str_: str_.as_bytes(), pattern: pattern.as_bytes(), simple, string_position: 0, pattern_position: 0, star: None, mark: 0 };
    while matcher.string_position < matcher.str_.len() || matcher.pattern_position < matcher.pattern.len() {
        match matcher.step() {
            Step::Next => {}
            Step::Done(result) => return result,
            Step::Backtrack if !matcher.backtrack() => return false,
            Step::Backtrack => {}
        }
    }
    true
}

/// matchFixedSuffix checks a star-free pattern already known to fit in str.
fn match_fixed_suffix(str_: &[u8], pattern: &[u8]) -> bool {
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
pub fn match_as_pattern_prefix(pattern: &str, text: &str) -> bool {
    let pattern_bytes = pattern.as_bytes();
    let text_bytes = text.as_bytes();
    let mut i = 0;
    while i < text_bytes.len() && i < pattern_bytes.len() {
        if pattern_bytes[i] == b'*' {
            return true;
        }
        if pattern_bytes[i] == b'?' {
            i += 1;
            continue;
        }
        if pattern_bytes[i] != text_bytes[i] {
            return false;
        }
        i += 1;
    }
    text_bytes.len() <= pattern_bytes.len()
}
