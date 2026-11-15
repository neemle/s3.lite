//! PORT OF go-src/cmd/erasure-errors.go (29 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::errors;
use once_cell::sync::Lazy;

// ErasureError - an erasure-coded operation that cannot meet its quorum or has nothing to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum ErasureError {
    /// did not meet read quorum.
    #[error("Read failed. Insufficient number of drives online")]
    ReadQuorum,
    /// did not meet write quorum.
    #[error("Write failed. Insufficient number of drives online")]
    WriteQuorum,
    /// returned when healing is attempted on a previously healed disks.
    #[error("No healing is required")]
    NoHealRequired,
}

impl ErasureError {
    /// The shared `anyhow` form of the error, for APIs that hand out `&Error` (the quorum reducers).
    pub fn shared(self) -> &'static anyhow::Error {
        static READ: std::sync::LazyLock<anyhow::Error> = std::sync::LazyLock::new(|| anyhow::Error::new(ErasureError::ReadQuorum));
        static WRITE: std::sync::LazyLock<anyhow::Error> = std::sync::LazyLock::new(|| anyhow::Error::new(ErasureError::WriteQuorum));
        static HEAL: std::sync::LazyLock<anyhow::Error> = std::sync::LazyLock::new(|| anyhow::Error::new(ErasureError::NoHealRequired));
        match self {
            ErasureError::ReadQuorum => &READ,
            ErasureError::WriteQuorum => &WRITE,
            ErasureError::NoHealRequired => &HEAL,
        }
    }
}

s3lite_gostd::typed_error_copy!(ErasureError);
