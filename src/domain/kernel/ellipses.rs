//! silo-pkg shim `ellipses` (owner: G5) -- github.com/pgsty/silo-pkg/v3/ellipses
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use crate::prelude::*;
use once_cell::sync::Lazy;
use regex::Regex;
use std::ops::{Deref, DerefMut};

/// Ellipses constants
pub const openBraces: &str = "{";
pub const closeBraces: &str = "}";
pub const ellipses: &str = "...";

// Ellipses regex - (.*)(\{[0-9a-z]*\.\.\.[0-9a-z]*\})(.*)
static regexpEllipses: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?s)(.*)(\{[0-9a-z]*\.\.\.[0-9a-z]*\})(.*)").unwrap());
// List regex - (.*)(\{[^,{}]*(,[^,{}]*)+\})(.*)
static regexpList: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?s)(.*)(\{[^,{}]*(?:,[^,{}]*)+\})(.*)").unwrap());

/// ErrInvalidEllipsesFormatFn - invalid ellipsis format.
pub fn ErrInvalidEllipsesFormatFn(arg: &str) -> Error {
    anyhow!(
        "Invalid ellipsis format in ({}), Ellipsis range must be provided in format {{N...M}} where N and M are \
         positive integers, M must be greater than N,  with an allowed minimum range of 4",
        arg
    )
}

/// ErrInvalidListFormatFn - invalid list format.
pub fn ErrInvalidListFormatFn(arg: &str) -> Error {
    anyhow!(
        "Invalid list format in ({}), List must be provided in format {{a,b,c}}",
        arg
    )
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
        let mut labels: Vec<String> = Vec::with_capacity(self.Seq.len());
        for s in self.Seq.iter() {
            labels.push(format!("{}{}{}", self.Prefix, s, self.Suffix));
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
    /// Expand expands all the patterns in the argument, returning the list of
    /// label combinations (each combination is a list of strings to be joined,
    /// left to right). The LEFT-most pattern varies fastest: `node{1...2}/data{1...2}` expands to
    /// node1/data1, node2/data1, node1/data2, node2/data2, which is the drive order of the erasure sets (and so of
    /// format.json) in Go. Go keeps its patterns right to left (findPatterns discovers them from the end) and
    /// argExpander appends the outer label last; the same is done here on the reversed list, so a deployment formatted
    /// by the Go binary has the same drive indexes in the Rust node and vice versa.
    pub fn Expand(&self) -> Vec<Vec<String>> {
        let labels: Vec<Vec<String>> = self.0.iter().rev().map(|p| p.Expand()).collect();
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

/// HasList - returns true if the arg has a comma separated list pattern {a,b,c}.
pub fn HasList(arg: &str) -> bool {
    regexpList.is_match(arg)
}

// Parses an ellipses range pattern of following style
// `{1...64}`
// `{33...64}`
fn parseEllipsesRange(pattern: &str) -> Result<Vec<String>> {
    if !pattern.contains(openBraces) || !pattern.contains(closeBraces) {
        return Err(anyhow!("Invalid argument"));
    }
    let pattern = pattern.strip_prefix(openBraces).unwrap_or(pattern);
    let pattern = pattern.strip_suffix(closeBraces).unwrap_or(pattern);
    let parts: Vec<&str> = pattern.split(ellipses).collect();
    if parts.len() != 2 {
        return Err(anyhow!("Invalid argument"));
    }
    let (s0, s1) = (parts[0], parts[1]);
    // Try numeric (decimal) range first.
    let startN = s0.parse::<u64>();
    let endN = s1.parse::<u64>();
    if let (Ok(start), Ok(end)) = (&startN, &endN) {
        return numericRange(s0, s1, *start, *end);
    }
    // Single lower case alpha ranges, e.g. {a...z}
    if let Some(r) = alphaRange(s0, s1) {
        return r;
    }
    match startN {
        Err(e) => Err(anyhow!("strconv.ParseUint: parsing {:?}: {}", s0, e)),
        Ok(_) => Err(anyhow!("strconv.ParseUint: parsing {:?}: {}", s1, endN.unwrap_err())),
    }
}

/// numericRange - `{start...end}`; the numbers are zero padded to the width of `s1` when either bound has a leading 0.
fn numericRange(s0: &str, s1: &str, start: u64, end: u64) -> Result<Vec<String>> {
    if start > end {
        return Err(anyhow!("Invalid argument:range start cannot be bigger than end"));
    }
    let padded = (s0.starts_with('0') && s0.len() > 1) || s1.starts_with('0');
    let seq = (start..=end)
        .map(|i| {
            if padded {
                format!("{:0width$}", i, width = s1.len())
            } else {
                format!("{}", i)
            }
        })
        .collect();
    Ok(seq)
}

/// alphaRange - `{a...z}` with single lower case letters; None when the bounds are not such letters.
fn alphaRange(s0: &str, s1: &str) -> Option<Result<Vec<String>>> {
    if s0.chars().count() != 1 || s1.chars().count() != 1 {
        return None;
    }
    let a = s0.chars().next().unwrap();
    let b = s1.chars().next().unwrap();
    if !a.is_ascii_lowercase() || !b.is_ascii_lowercase() {
        return None;
    }
    if a > b {
        return Some(Err(anyhow!("Invalid argument:range start cannot be bigger than end")));
    }
    Some(Ok((a as u8..=b as u8).map(|c| (c as char).to_string()).collect()))
}

/// FindEllipsesPatterns finds all ellipses patterns, recursively and parses the ranges numerates them.
/// The result is ordered left to right.
pub fn FindEllipsesPatterns(arg: &str) -> Result<ArgPattern> {
    findPatterns(arg, &regexpEllipses, parseEllipsesRange, ErrInvalidEllipsesFormatFn)
}

fn findPatterns(
    arg: &str,
    re: &Regex,
    parse: fn(&str) -> Result<Vec<String>>,
    invalid: fn(&str) -> Error,
) -> Result<ArgPattern> {
    let mut patterns: Vec<Pattern> = Vec::new();
    let Some(caps) = re.captures(arg) else {
        // We throw an error if arg doesn't have any recognizable ellipses pattern.
        return Err(invalid(arg));
    };
    let (mut prefix, mut mid, mut suffix) = captureParts(&caps);
    // The greedy prefix group may still contain further patterns; walk from the
    // right-most pattern towards the left-most and prepend.
    loop {
        let seq = parse(&mid)?;
        if !re.is_match(&prefix) {
            patterns.push(Pattern {
                Prefix: prefix.clone(),
                Suffix: suffix.clone(),
                Seq: seq,
            });
            break;
        }
        patterns.push(Pattern {
            Prefix: String::new(),
            Suffix: suffix.clone(),
            Seq: seq,
        });
        let next = captureParts(&re.captures(&prefix).unwrap());
        (prefix, mid, suffix) = next;
    }
    // Check if any stray ellipses are present.
    let first = patterns.last().map(|p| p.Prefix.clone()).unwrap_or_default();
    let strayPrefix = first.contains(ellipses) || first.contains(openBraces) || first.contains(closeBraces);
    if strayPrefix || patterns.iter().any(|p| p.Suffix.contains(ellipses)) {
        return Err(invalid(arg));
    }
    // Reverse so the result is ordered left to right.
    patterns.reverse();
    Ok(ArgPattern(patterns))
}

/// captureParts - the (prefix, mid, suffix) capture groups of a pattern match.
fn captureParts(c: &regex::Captures) -> (String, String, String) {
    let group = |i: usize| c.get(i).map(|m| m.as_str()).unwrap_or("").to_string();
    (group(1), group(2), group(3))
}

fn parseListRange(pattern: &str) -> Result<Vec<String>> {
    let p = pattern.strip_prefix(openBraces).unwrap_or(pattern);
    let p = p.strip_suffix(closeBraces).unwrap_or(p);
    Ok(p.split(',').map(|s| s.to_string()).collect())
}

/// FindListPatterns finds all comma separated list patterns {a,b,c}.
pub fn FindListPatterns(arg: &str) -> Result<ArgPattern> {
    findPatterns(arg, &regexpList, parseListRange, ErrInvalidListFormatFn)
}
