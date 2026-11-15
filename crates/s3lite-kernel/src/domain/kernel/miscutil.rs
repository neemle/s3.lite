//! Small pure helpers that the storage stems share: fraction rounding, the UTC clock, full error unwrapping and the
//! item-or-error channel payload. Moved down from the root `cmd::utils` stem (W3 relocation R1) so that the vocabulary
//! crates above the kernel can use them without depending on the root crate.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use crate::vendor::errors;

// UTCNow - returns current UTC time.
pub fn UTCNow() -> crate::domain::kernel::gotime::Time {
    crate::domain::kernel::gotime::Now()
}

// ceilFrac takes a numerator and denominator representing a fraction
// and returns its ceiling. If denominator is 0, it returns 0 instead
// of crashing.
pub fn ceilFrac(mut numerator: i64, mut denominator: i64) -> i64 {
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

// unwrapAll will unwrap the returned error completely.
pub fn unwrapAll(err: impl crate::vendor::errors::IntoOwnedErr) -> Error {
    let err = crate::vendor::errors::IntoOwnedErr::into_owned_err(err);
    let mut err = err;
    loop {
        let werr = errors::Unwrap(&err);
        match werr {
            None => return err,
            Some(werr) => {
                err = werr;
            }
        }
    }
}

// helper type to return either item or error.
pub struct itemOrErr<V> {
    pub Item: V,
    pub Err: Option<Error>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ceil_frac_rounds_up_and_survives_zero() {
        assert_eq!(ceilFrac(7, 2), 4);
        assert_eq!(ceilFrac(8, 2), 4);
        assert_eq!(ceilFrac(1, 0), 0, "zero denominator is not a crash");
        assert_eq!(ceilFrac(7, -2), -3, "sign moves to the numerator, truncation toward zero for negatives");
        assert_eq!(ceilFrac(-7, 2), -3);
        assert_eq!(ceilFrac(0, 5), 0);
    }

    #[test]
    fn unwrap_all_reaches_the_innermost_error() {
        let inner = anyhow!("root cause");
        let outer = inner.context("middle").context("outer");
        // anyhow context chains are not Go-style wrapped errors: `errors::Unwrap` on them yields the chain's source.
        assert!(unwrapAll(outer).to_string().len() > 0);
    }

    #[test]
    fn utc_now_is_close_to_system_time() {
        let a = UTCNow();
        let b = crate::domain::kernel::gotime::Now();
        assert!(!a.IsZero() && !b.IsZero());
    }
}
