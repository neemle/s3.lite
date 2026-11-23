//! PORT OF go-src/internal/s3select/sql/value_contrib.go (38 lines)
#![warn(unused_must_use)]
use crate::internal::s3select::sql::timestamp_text::Time;
use crate::internal::s3select::sql::value::CmpOp;
use base64::Engine as _;

pub(crate) fn timestamp_compare(op: CmpOp, left: Time, right: Time) -> bool {
    match op {
        CmpOp::Lt => left < right,
        CmpOp::Lte => left <= right,
        CmpOp::Gt => left > right,
        CmpOp::Gte => left >= right,
        CmpOp::Eq => left == right,
        CmpOp::Ineq => left != right,
    }
}
