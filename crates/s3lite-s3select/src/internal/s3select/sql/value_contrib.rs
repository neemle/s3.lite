//! PORT OF go-src/internal/s3select/sql/value_contrib.go (38 lines)
#![warn(unused_must_use)]
use super::*;

pub(crate) fn timestamp_compare(op: &str, left: Time, right: Time) -> bool {
    match op {
        OP_LT => return left < right,
        OP_LTE => return left < right || left == right,
        OP_GT => return left > right,
        OP_GTE => return left > right || left == right,
        OP_EQ => return left == right,
        OP_INEQ => return !(left == right),
        _ => {}
    }
    // This case does not happen
    false
}
