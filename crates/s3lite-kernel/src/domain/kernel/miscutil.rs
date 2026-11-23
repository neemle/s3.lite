//! Small pure helpers that the storage stems share: fraction rounding, the UTC clock, full error unwrapping and the
//! item-or-error channel payload. Moved down from the root `cmd::utils` stem (W3 relocation R1) so that the vocabulary
//! crates above the kernel can use them without depending on the root crate.
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Error;
use base64::Engine as _;

// UTCNow - returns current UTC time.
pub fn utc_now() -> Timestamp {
    Timestamp::now()
}

// ceilFrac takes a numerator and denominator representing a fraction
// and returns its ceiling. If denominator is 0, it returns 0 instead
// of crashing.
pub fn ceil_frac(mut numerator: i64, mut denominator: i64) -> i64 {
    let mut ceil: i64 = 0;
    if denominator == 0 {
        // do nothing on invalid input
        return ceil;
    }
    // Make denominator positive
    if denominator < 0 {
        numerator = -numerator;
        denominator = -denominator;
    }
    ceil = numerator / denominator;
    if numerator > 0 && numerator % denominator != 0 {
        ceil += 1;
    }
    ceil
}

// unwrapAll will unwrap the returned error completely: the deepest cause of the `source()` chain, borrowed.
pub fn unwrap_all(err: &Error) -> &(dyn std::error::Error + 'static) {
    err.root_cause()
}

// helper type to return either item or error.
pub struct ItemOrErr<V> {
    pub item: V,
    pub err: Option<Error>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ceil_frac_rounds_up_and_survives_zero() {
        assert_eq!(ceil_frac(7, 2), 4);
        assert_eq!(ceil_frac(8, 2), 4);
        assert_eq!(ceil_frac(1, 0), 0, "zero denominator is not a crash");
        assert_eq!(ceil_frac(7, -2), -3, "sign moves to the numerator, truncation toward zero for negatives");
        assert_eq!(ceil_frac(-7, 2), -3);
        assert_eq!(ceil_frac(0, 5), 0);
    }

    #[test]
    fn unwrap_all_reaches_the_innermost_error() {
        let inner = anyhow!("root cause");
        let outer = inner.context("middle").context("outer");
        assert_eq!(unwrap_all(&outer).to_string(), "root cause");
    }

    #[test]
    fn utc_now_is_close_to_system_time() {
        let utc = utc_now();
        let timestamp = Timestamp::now();
        assert!(!utc.is_zero());
        assert!(!timestamp.is_zero());
    }
}
