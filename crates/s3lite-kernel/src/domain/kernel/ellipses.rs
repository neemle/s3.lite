//! pkg shim `ellipses` (owner: G5) -- pkg/ellipses
#![warn(unused_must_use)]
use crate::prelude::*;
use std::sync::LazyLock;
use regex::Regex;
use std::ops::{Deref, DerefMut};

/// Ellipses constants
pub(crate) const OPEN_BRACES: &str = "{";
pub(crate) const CLOSE_BRACES: &str = "}";
pub const ELLIPSES: &str = "...";

// Ellipses regex - (.*)({[0-9a-z]*\.\.\.[0-9a-z]*})(.*)
static REGEXP_ELLIPSES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(.*)(\{[0-9a-z]*\.\.\.[0-9a-z]*\})(.*)").unwrap());
// List regex - (.*)({[0-9a-z]+[,[0-9a-z]+]?})(.*), verbatim from pkg (note: `[,[0-9a-z]` is ONE character class
// containing ',', '[' and the alphanumerics; `]?` is an optional literal).
static REGEXP_LIST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(.*)(\{[0-9a-z]+[,\[0-9a-z]+\]?\})(.*)").unwrap());

/// ErrInvalidEllipsesFormatFn - invalid ellipsis format.
pub fn err_invalid_ellipses_format_fn(arg: &str) -> Error {
    anyhow!(
        "invalid ellipsis format in ({}), ellipsis range must be provided in format {{N...M}} where N and M are \
         positive integers, M must be greater than N,  with an allowed minimum range of 4",
        arg
    )
}

/// ErrInvalidListFormatFn - invalid list format.
pub fn err_invalid_list_format_fn(arg: &str) -> Error {
    anyhow!("invalid list format in ({})", arg)
}

/// Pattern - holds a prefix, a suffix and a sequence of values in between.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pattern {
    pub prefix: String,
    pub suffix: String,
    pub seq: Vec<String>,
}

impl Pattern {
    /// Expand expands a ellipses pattern.
    pub fn expand(&self) -> Vec<String> {
        let mut labels: Vec<String> = Vec::new();
        for pattern in self.seq.iter() {
            labels.push(format!("{}{}{}", self.prefix, pattern, self.suffix));
        }
        labels
    }

    /// HasSuffix checks if the pattern has a suffix.
    pub fn has_suffix(&self) -> bool {
        !self.suffix.is_empty()
    }
}

/// ArgPattern contains a list of patterns provided in the input.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArgPattern(pub Vec<Pattern>);

impl Deref for ArgPattern {
    type Target = Vec<Pattern>;
    fn deref(&self) -> &Vec<Pattern> {
        &self.0
    }
}
impl DerefMut for ArgPattern {
    fn deref_mut(&mut self) -> &mut Vec<Pattern> {
        &mut self.0
    }
}
impl From<Vec<Pattern>> for ArgPattern {
    fn from(value: Vec<Pattern>) -> Self {
        ArgPattern(value)
    }
}

impl ArgPattern {
    /// Expand - expands all the ellipses patterns in the given argument. The patterns are kept in the order pkg
    /// discovers them (right to left), the first pattern's labels are the outermost loop.
    pub fn expand(&self) -> Vec<Vec<String>> {
        let labels: Vec<Vec<String>> = self.0.iter().map(Pattern::expand).collect();
        arg_expander(&labels)
    }

    /// Total number of combinations.
    pub fn total(&self) -> u64 {
        let mut total: u64 = 1;
        for pattern in self.0.iter() {
            total *= pattern.seq.len() as u64;
        }
        total
    }
}

/// argExpander - recursively expands labels into a cartesian product.
pub fn arg_expander(lbls: &[Vec<String>]) -> Vec<Vec<String>> {
    if lbls.is_empty() {
        return Vec::new();
    }
    if lbls.len() == 1 {
        return lbls[0].iter().map(|label| vec![label.clone()]).collect();
    }
    let mut out: Vec<Vec<String>> = Vec::new();
    // Go: for each label of the first list, expand the rest and append the label AFTER the rest's labels.
    for lbl in lbls[0].iter() {
        let rest = arg_expander(&lbls[1..]);
        for rest_labels in rest {
            let mut combined = rest_labels;
            combined.push(lbl.clone());
            out.push(combined);
        }
    }
    out
}

/// HasEllipses - returns true if all of the given args have a ellipses pattern.
pub fn has_ellipses(args: &[&str]) -> bool {
    let mut ok = true;
    for arg in args.iter() {
        ok = ok
            && (arg.matches(ELLIPSES).count() > 0
                || (arg.matches(OPEN_BRACES).count() > 0 && arg.matches(CLOSE_BRACES).count() > 0));
    }
    ok
}

/// HasList - returns true if the arg has a list type pattern {1,3,5}.
pub fn has_list(arg: &str) -> bool {
    REGEXP_LIST.is_match(arg)
}

// Parses an ellipses range pattern of following style
// `{1...64}`
// `{33...64}`
fn parse_ellipses_range(pattern: &str) -> Result<Vec<String>> {
    // `pattern` is the `{N...M}` capture of regexpEllipses: both braces and exactly one ellipsis are guaranteed
    let inner = &pattern[1..pattern.len() - 1];
    let (first, second) = inner.split_once(ELLIPSES).unwrap_or((inner, ""));
    let parts = [first, second];
    let (start, start_hex) = parse_decimal_or_hex(parts[0])?;
    let (end, end_hex) = parse_decimal_or_hex(parts[1])?;
    if start > end {
        return Err(anyhow!("incorrect range start {} cannot be bigger than end {}", start, end));
    }
    let padded = (parts[0].starts_with('0') && parts[0].len() > 1) || parts[1].starts_with('0');
    Ok((start..=end).map(|i| format_range_value(i, padded, start_hex || end_hex, parts[1].len())).collect())
}

/// Parses a range bound as decimal first, then as hexadecimal; the flag tells that hexadecimal was needed.
fn parse_decimal_or_hex(text: &str) -> Result<(u64, bool)> {
    match parse_uint_go(text, 10) {
        Ok(value) => Ok((value, false)),
        // Look for hexadecimal conversions if any.
        Err(_) => Ok((parse_uint_go(text, 16)?, true)),
    }
}

fn format_range_value(i: u64, padded: bool, hexadecimal: bool, width: usize) -> String {
    match (padded, hexadecimal) {
        (true, true) => format!("{:0width$x}", i, width = width),
        (true, false) => format!("{:0width$}", i, width = width),
        (false, true) => format!("{:x}", i),
        (false, false) => format!("{}", i),
    }
}

/// FindEllipsesPatterns finds all ellipses patterns, recursively and parses the ranges numerically.
/// Like pkg the result is ordered right to left (the right-most pattern is discovered first).
pub fn find_ellipses_patterns(arg: &str) -> Result<ArgPattern> {
    find_patterns(arg, &REGEXP_ELLIPSES, parse_ellipses_range, err_invalid_ellipses_format_fn)
}

/// captureParts - the (prefix, mid, suffix) capture groups of a pattern match.
fn capture_parts(captures: &regex::Captures) -> [String; 3] {
    let group = |i: usize| captures.get(i).map(|group_match| group_match.as_str()).unwrap_or("").to_string();
    [group(1), group(2), group(3)]
}

// findPatterns - finds all patterns, recursively and parses the ranges numerically.
fn find_patterns(
    arg: &str,
    re: &Regex,
    pattern_parser: fn(&str) -> Result<Vec<String>>,
    invalid: fn(&str) -> Error,
) -> Result<ArgPattern> {
    let mut patterns: Vec<Pattern> = Vec::new();
    let Some(caps) = re.captures(arg) else {
        // We throw an error if arg doesn't have any recognizable ellipses pattern.
        return Err(invalid(arg));
    };
    let mut parts: [String; 3] = capture_parts(&caps);
    while re.is_match(&parts[0]) {
        let seq = pattern_parser(&parts[1])?;
        patterns.push(Pattern { prefix: String::new(), suffix: parts[2].clone(), seq: seq });
        // the prefix matched, so it has a capture of its own
        parts = re.captures(&parts[0]).map(|captures| capture_parts(&captures)).unwrap_or_default();
    }
    let seq = pattern_parser(&parts[1])?;
    patterns.push(Pattern { prefix: parts[0].clone(), suffix: parts[2].clone(), seq: seq });
    // Check if any of the prefix or suffixes now have flower braces
    // left over, in such a case we generally think that there is
    // perhaps a typo in users input and error out accordingly.
    for pattern in patterns.iter() {
        if pattern.prefix.contains(OPEN_BRACES) || pattern.prefix.contains(CLOSE_BRACES) {
            return Err(err_invalid_ellipses_format_fn(arg));
        }
        if pattern.suffix.contains(OPEN_BRACES) || pattern.suffix.contains(CLOSE_BRACES) {
            return Err(err_invalid_ellipses_format_fn(arg));
        }
    }
    Ok(ArgPattern(patterns))
}

// Parses a list pattern of following style `{1,3,4}`
fn parse_list_range(pattern: &str) -> Result<Vec<String>> {
    // `pattern` is the `{a,b,..}` capture of regexpList, braces included
    let inner = &pattern[1..pattern.len() - 1];
    let seq: Vec<String> = inner.split(',').map(std::string::ToString::to_string).collect();
    if seq.len() < 2 {
        return Err(anyhow!("invalid argument"));
    }
    if seq.iter().any(std::string::String::is_empty) {
        return Err(anyhow!("invalid argument"));
    }
    Ok(seq)
}

/// FindListPatterns finds all list patterns, recursively and parses the ranges numerically.
pub fn find_list_patterns(arg: &str) -> Result<ArgPattern> {
    find_patterns(arg, &REGEXP_LIST, parse_list_range, err_invalid_list_format_fn)
}

// strconv.ParseUint(s, base, 64): digits of the base only (no sign, no underscores).
fn parse_uint_go(text: &str, base: u32) -> Result<u64> {
    let fail = |why: &str| anyhow!("strconv.ParseUint: parsing {:?}: {}", text, why);
    if text.is_empty() || !text.chars().all(|character| character.is_digit(base)) {
        return Err(fail("invalid syntax"));
    }
    u64::from_str_radix(text, base).map_err(|_| fail("value out of range"))
}
