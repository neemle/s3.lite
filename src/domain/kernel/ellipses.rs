//! silo-pkg shim `ellipses` (owner: G5) -- github.com/pgsty/silo-pkg/v3/ellipses
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use once_cell::sync::Lazy;
use regex::Regex;
use std::ops::{Deref, DerefMut};

/// Ellipses constants
pub const openBraces: &str = "{";
pub const closeBraces: &str = "}";
pub const ellipses: &str = "...";

// Ellipses regex - (.*)({[0-9a-z]*\.\.\.[0-9a-z]*})(.*)
static regexpEllipses: Lazy<Regex> = Lazy::new(|| Regex::new(r"(.*)(\{[0-9a-z]*\.\.\.[0-9a-z]*\})(.*)").unwrap());
// List regex - (.*)({[0-9a-z]+[,[0-9a-z]+]?})(.*), verbatim from silo-pkg (note: `[,[0-9a-z]` is ONE character class
// containing ',', '[' and the alphanumerics; `]?` is an optional literal).
static regexpList: Lazy<Regex> = Lazy::new(|| Regex::new(r"(.*)(\{[0-9a-z]+[,\[0-9a-z]+\]?\})(.*)").unwrap());

/// ErrInvalidEllipsesFormatFn - invalid ellipsis format.
pub fn ErrInvalidEllipsesFormatFn(arg: &str) -> Error {
    anyhow!(
        "invalid ellipsis format in ({}), ellipsis range must be provided in format {{N...M}} where N and M are \
         positive integers, M must be greater than N,  with an allowed minimum range of 4",
        arg
    )
}

/// ErrInvalidListFormatFn - invalid list format.
pub fn ErrInvalidListFormatFn(arg: &str) -> Error {
    anyhow!("invalid list format in ({})", arg)
}

/// Pattern - holds a prefix, a suffix and a sequence of values in between.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pattern {
    pub Prefix: String,
    pub Suffix: String,
    pub Seq: Vec<String>,
}

impl Pattern {
    /// Expand expands a ellipses pattern.
    pub fn Expand(&self) -> Vec<String> {
        let mut labels: Vec<String> = Vec::new();
        for v in self.Seq.iter() {
            labels.push(format!("{}{}{}", self.Prefix, v, self.Suffix));
        }
        labels
    }

    /// HasSuffix checks if the pattern has a suffix.
    pub fn HasSuffix(&self) -> bool {
        !self.Suffix.is_empty()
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
    fn from(v: Vec<Pattern>) -> Self {
        ArgPattern(v)
    }
}

impl ArgPattern {
    /// Expand - expands all the ellipses patterns in the given argument. The patterns are kept in the order silo-pkg
    /// discovers them (right to left), the first pattern's labels are the outermost loop.
    pub fn Expand(&self) -> Vec<Vec<String>> {
        let labels: Vec<Vec<String>> = self.0.iter().map(|p| p.Expand()).collect();
        argExpander(&labels)
    }

    /// Total number of combinations.
    pub fn Total(&self) -> u64 {
        let mut t: u64 = 1;
        for p in self.0.iter() {
            t *= p.Seq.len() as u64;
        }
        t
    }
}

/// argExpander - recursively expands labels into a cartesian product.
pub fn argExpander(lbls: &[Vec<String>]) -> Vec<Vec<String>> {
    if lbls.is_empty() {
        return Vec::new();
    }
    if lbls.len() == 1 {
        return lbls[0].iter().map(|v| vec![v.clone()]).collect();
    }
    let mut out: Vec<Vec<String>> = Vec::new();
    // Go: for each label of the first list, expand the rest and append the label AFTER the rest's labels.
    for lbl in lbls[0].iter() {
        let rest = argExpander(&lbls[1..]);
        for r in rest {
            let mut v = r;
            v.push(lbl.clone());
            out.push(v);
        }
    }
    out
}

/// HasEllipses - returns true if all of the given args have a ellipses pattern.
pub fn HasEllipses(args: &[&str]) -> bool {
    let mut ok = true;
    for arg in args.iter() {
        ok = ok
            && (arg.matches(ellipses).count() > 0
                || (arg.matches(openBraces).count() > 0 && arg.matches(closeBraces).count() > 0));
    }
    ok
}

/// HasList - returns true if the arg has a list type pattern {1,3,5}.
pub fn HasList(arg: &str) -> bool {
    regexpList.is_match(arg)
}

// Parses an ellipses range pattern of following style
// `{1...64}`
// `{33...64}`
fn parseEllipsesRange(pattern: &str) -> Result<Vec<String>> {
    if !pattern.contains(openBraces) {
        return Err(anyhow!("invalid argument"));
    }
    if !pattern.contains(closeBraces) {
        return Err(anyhow!("invalid argument"));
    }
    let pattern = pattern.strip_prefix(openBraces).unwrap_or(pattern);
    let pattern = pattern.strip_suffix(closeBraces).unwrap_or(pattern);
    let parts: Vec<&str> = pattern.split(ellipses).collect();
    if parts.len() != 2 {
        return Err(anyhow!("invalid argument"));
    }
    let mut hexadecimal = false;
    let start = match parseUintGo(parts[0], 10) {
        Ok(v) => v,
        Err(_) => {
            // Look for hexadecimal conversions if any.
            let v = parseUintGo(parts[0], 16)?;
            hexadecimal = true;
            v
        }
    };
    let end = match parseUintGo(parts[1], 10) {
        Ok(v) => v,
        Err(_) => {
            let v = parseUintGo(parts[1], 16)?;
            hexadecimal = true;
            v
        }
    };
    if start > end {
        return Err(anyhow!("incorrect range start {} cannot be bigger than end {}", start, end));
    }
    let padded = (parts[0].starts_with('0') && parts[0].len() > 1) || parts[1].starts_with('0');
    let width = parts[1].len();
    let mut seq: Vec<String> = Vec::new();
    let mut i = start;
    loop {
        seq.push(match (padded, hexadecimal) {
            (true, true) => format!("{:0width$x}", i, width = width),
            (true, false) => format!("{:0width$}", i, width = width),
            (false, true) => format!("{:x}", i),
            (false, false) => format!("{}", i),
        });
        if i == end {
            break;
        }
        i += 1;
    }
    Ok(seq)
}

/// FindEllipsesPatterns finds all ellipses patterns, recursively and parses the ranges numerically.
/// Like silo-pkg the result is ordered right to left (the right-most pattern is discovered first).
pub fn FindEllipsesPatterns(arg: &str) -> Result<ArgPattern> {
    findPatterns(arg, &regexpEllipses, parseEllipsesRange, ErrInvalidEllipsesFormatFn)
}

/// captureParts - the (prefix, mid, suffix) capture groups of a pattern match.
fn captureParts(c: &regex::Captures) -> [String; 3] {
    let group = |i: usize| c.get(i).map(|m| m.as_str()).unwrap_or("").to_string();
    [group(1), group(2), group(3)]
}

// findPatterns - finds all patterns, recursively and parses the ranges numerically.
fn findPatterns(
    arg: &str,
    re: &Regex,
    patternParser: fn(&str) -> Result<Vec<String>>,
    invalid: fn(&str) -> Error,
) -> Result<ArgPattern> {
    let mut patterns: Vec<Pattern> = Vec::new();
    let Some(caps) = re.captures(arg) else {
        // We throw an error if arg doesn't have any recognizable ellipses pattern.
        return Err(invalid(arg));
    };
    let mut parts: Option<[String; 3]> = Some(captureParts(&caps));
    let mut patternFound = re.is_match(&parts.as_ref().unwrap()[0]);
    while patternFound {
        let p = parts.as_ref().unwrap();
        let seq = patternParser(&p[1])?;
        patterns.push(Pattern { Prefix: String::new(), Suffix: p[2].clone(), Seq: seq });
        parts = re.captures(&p[0]).map(|c| captureParts(&c));
        if let Some(np) = &parts {
            patternFound = re.is_match(&np[0]);
            continue;
        }
        break;
    }
    if let Some(p) = &parts {
        let seq = patternParser(&p[1])?;
        patterns.push(Pattern { Prefix: p[0].clone(), Suffix: p[2].clone(), Seq: seq });
    }
    // Check if any of the prefix or suffixes now have flower braces
    // left over, in such a case we generally think that there is
    // perhaps a typo in users input and error out accordingly.
    for pattern in patterns.iter() {
        if pattern.Prefix.contains(openBraces) || pattern.Prefix.contains(closeBraces) {
            return Err(ErrInvalidEllipsesFormatFn(arg));
        }
        if pattern.Suffix.contains(openBraces) || pattern.Suffix.contains(closeBraces) {
            return Err(ErrInvalidEllipsesFormatFn(arg));
        }
    }
    Ok(ArgPattern(patterns))
}

// Parses a list pattern of following style `{1,3,4}`
fn parseListRange(pattern: &str) -> Result<Vec<String>> {
    if !pattern.starts_with(openBraces) {
        return Err(anyhow!("invalid argument"));
    }
    if !pattern.ends_with(closeBraces) {
        return Err(anyhow!("invalid argument"));
    }
    let p = pattern.strip_prefix(openBraces).unwrap_or(pattern);
    let p = p.strip_suffix(closeBraces).unwrap_or(p);
    let seq: Vec<String> = p.split(',').map(|s| s.to_string()).collect();
    if seq.len() < 2 {
        return Err(anyhow!("invalid argument"));
    }
    if seq.iter().any(|s| s.is_empty()) {
        return Err(anyhow!("invalid argument"));
    }
    Ok(seq)
}

/// FindListPatterns finds all list patterns, recursively and parses the ranges numerically.
pub fn FindListPatterns(arg: &str) -> Result<ArgPattern> {
    findPatterns(arg, &regexpList, parseListRange, ErrInvalidListFormatFn)
}

// strconv.ParseUint(s, base, 64): digits of the base only (no sign, no underscores).
fn parseUintGo(s: &str, base: u32) -> Result<u64> {
    let fail = |why: &str| anyhow!("strconv.ParseUint: parsing {:?}: {}", s, why);
    if s.is_empty() || !s.chars().all(|c| c.is_digit(base)) {
        return Err(fail("invalid syntax"));
    }
    u64::from_str_radix(s, base).map_err(|_| fail("value out of range"))
}
