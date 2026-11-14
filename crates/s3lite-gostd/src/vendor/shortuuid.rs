//! vendor shim `shortuuid` (owner: G3) -- stand-in for github.com/lithammer/shortuuid/v4.
//! Base57-encoded v4 UUIDs (22 chars).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

pub const DefaultAlphabet: &str = "23456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

// numToString encodes `num` using the alphabet, least-significant digit first, padded to `length`.
fn numToString(mut num: u128, alphabet: &[char], length: usize) -> String {
    let base = alphabet.len() as u128;
    let mut out: Vec<char> = Vec::new();
    while num > 0 {
        let digit = (num % base) as usize;
        num /= base;
        out.push(alphabet[digit]);
    }
    while out.len() < length {
        out.push(alphabet[0]);
    }
    out.into_iter().collect()
}

// encodedLength returns ceil(log(2^128) / log(len(alphabet))).
fn encodedLength(alphabetLen: usize) -> usize {
    ((128.0f64 * std::f64::consts::LN_2) / (alphabetLen as f64).ln()).ceil() as usize
}

// NewWithAlphabet returns a new UUIDv4, encoded with the given alphabet.
pub fn NewWithAlphabet(abc: &str) -> String {
    let alphabet: Vec<char> = if abc.is_empty() { DefaultAlphabet.chars().collect() } else { abc.chars().collect() };
    let u = uuid::Uuid::new_v4();
    numToString(u.as_u128(), &alphabet, encodedLength(alphabet.len()))
}

// New returns a new UUIDv4, encoded to base57.
pub fn New() -> String {
    NewWithAlphabet(DefaultAlphabet)
}

// DefaultEncoder is the default base57 encoder.
pub fn Encode(u: &uuid::Uuid) -> String {
    let alphabet: Vec<char> = DefaultAlphabet.chars().collect();
    numToString(u.as_u128(), &alphabet, encodedLength(alphabet.len()))
}

// Decode decodes a base57 short uuid back to a UUID.
pub fn Decode(s: &str) -> Result<uuid::Uuid> {
    let alphabet: Vec<char> = DefaultAlphabet.chars().collect();
    let base = alphabet.len() as u128;
    let mut n: u128 = 0;
    for c in s.chars().rev() {
        let idx = alphabet.iter().position(|a| *a == c).ok_or_else(|| anyhow!("element '{}' is not part of the alphabet", c))?;
        n = n.checked_mul(base).and_then(|v| v.checked_add(idx as u128)).ok_or_else(|| anyhow!("overflow"))?;
    }
    Ok(uuid::Uuid::from_u128(n))
}
