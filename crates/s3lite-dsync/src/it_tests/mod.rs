//! Integration tests of the public contract of `s3lite-dsync`: the quorum mutex `DRWMutex` driven through the
//! `NetLocker` trait by in-memory lockers (`common::MemLocker`) with fault injection (offline, slow, panicking,
//! expiring entries). Timing tests run on tokio's paused clock, so they are deterministic and take no real time.
#![warn(unused_must_use)]

pub(crate) mod common;
pub(crate) mod contention;
pub(crate) mod expiry;
pub(crate) mod failures;
pub(crate) mod helpers;
pub(crate) mod panics;
pub(crate) mod quorum;
pub(crate) mod refresh;
pub(crate) mod unlock;
pub(crate) mod wire;
