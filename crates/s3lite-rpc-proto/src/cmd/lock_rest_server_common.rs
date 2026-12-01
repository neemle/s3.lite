//! PORT OF go-src/cmd/lock-rest-server-common.go (28 lines)
#![warn(unused_must_use)]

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

#[cfg(test)]
#[path = "lock_rest_server_common_tests.rs"]
mod lock_rest_server_common_tests;
