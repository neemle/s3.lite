//! vendor shim `subtle` (owner: G1) -- Go `crypto/subtle`.
//!
//! NOTE: Go's `ConstantTimeCompare` returns an int (1/0); the ported call site uses it as a bool,
//! so `ConstantTimeCompare` returns bool.  The int-returning forms are `ConstantTimeCompareInt` etc.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

/// ConstantTimeCompare reports whether the two slices x and y have equal contents.
/// The time taken is a function of the length of the slices and is independent of the contents.
/// If the lengths of x and y do not match it returns false immediately.
pub fn ConstantTimeCompare<A: AsRef<[u8]> + ?Sized, B: AsRef<[u8]> + ?Sized>(x: &A, y: &B) -> bool {
    let x = x.as_ref();
    let y = y.as_ref();
    if x.len() != y.len() {
        return false;
    }
    let mut v: u8 = 0;
    for i in 0..x.len() {
        v |= x[i] ^ y[i];
    }
    ConstantTimeByteEq(v, 0) == 1
}

/// Go-shaped int result of ConstantTimeCompare (1 if equal, else 0).
pub fn ConstantTimeCompareInt(x: &[u8], y: &[u8]) -> i32 {
    if ConstantTimeCompare(x, y) { 1 } else { 0 }
}

/// ConstantTimeSelect returns x if v == 1 and y if v == 0. Its behavior is undefined if v takes any other value.
pub fn ConstantTimeSelect(v: i32, x: i32, y: i32) -> i32 {
    !(v - 1) & x | (v - 1) & y
}

/// ConstantTimeByteEq returns 1 if x == y and 0 otherwise.
pub fn ConstantTimeByteEq(x: u8, y: u8) -> i32 {
    (((x ^ y) as u32).wrapping_sub(1) >> 31) as i32
}

/// ConstantTimeEq returns 1 if x == y and 0 otherwise.
pub fn ConstantTimeEq(x: i32, y: i32) -> i32 {
    (((((x ^ y) as u32) as u64).wrapping_sub(1)) >> 63) as i32
}

/// ConstantTimeLessOrEq returns 1 if x <= y and 0 otherwise. Its behavior is undefined if x or y are negative or > 2**31 - 1.
pub fn ConstantTimeLessOrEq(x: i32, y: i32) -> i32 {
    let x32 = x;
    let y32 = y;
    (((x32 - y32 - 1) as u32) >> 31) as i32
}

/// ConstantTimeCopy copies the contents of y into x (a slice of equal length) if v == 1.
/// If v == 0, x is left unchanged. Its behavior is undefined if v takes any other value.
pub fn ConstantTimeCopy(v: i32, x: &mut [u8], y: &[u8]) {
    if x.len() != y.len() {
        panic!("subtle: slices have different lengths");
    }
    let xmask = (v - 1) as u8;
    let ymask = (!(v - 1)) as u8;
    for i in 0..x.len() {
        x[i] = x[i] & xmask | y[i] & ymask;
    }
}

/// XORBytes sets dst[i] = x[i] ^ y[i] for all i < n = min(len(x), len(y)), returning n.
/// If dst does not have length at least n, XORBytes panics without writing anything to dst.
pub fn XORBytes(dst: &mut [u8], x: &[u8], y: &[u8]) -> usize {
    let n = std::cmp::min(x.len(), y.len());
    if n == 0 {
        return 0;
    }
    if n > dst.len() {
        panic!("subtle.XORBytes: dst too short");
    }
    for i in 0..n {
        dst[i] = x[i] ^ y[i];
    }
    n
}
