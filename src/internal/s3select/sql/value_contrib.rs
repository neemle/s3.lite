//! PORT OF go-src/internal/s3select/sql/value_contrib.go (38 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

pub fn timestampCompare(op: &str, left: Time, right: Time) -> bool {
    match op {
        opLt => return left < right,
        opLte => return left < right || left == right,
        opGt => return left > right,
        opGte => return left > right || left == right,
        opEq => return left == right,
        opIneq => return !(left == right),
        _ => {}
    }
    // This case does not happen
    false
}
