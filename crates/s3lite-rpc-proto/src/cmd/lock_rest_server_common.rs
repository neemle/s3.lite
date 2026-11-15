//! PORT OF go-src/cmd/lock-rest-server-common.go (28 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// LockError - the answers of the lock REST server; the Display text is the wire text (compared by the lock client and
// by peers of another version), pinned by tests/wire_error_codes.rs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum LockError {
    #[error("lock conflict")]
    Conflict,
    #[error("lock not initialized")]
    NotInitialized,
    #[error("lock not found")]
    NotFound,
}

impl s3lite_errkit::WireCode for LockError {
    const ALL: &'static [LockError] = &[
        LockError::Conflict,
        LockError::NotInitialized,
        LockError::NotFound,
    ];
}

s3lite_gostd::typed_error_copy!(LockError);
