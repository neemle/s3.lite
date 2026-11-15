//! Integration tests of the public contract of `s3lite-dsync`: the quorum mutex `DRWMutex` driven through the
//! `NetLocker` trait by in-memory lockers (`common::MemLocker`) with fault injection (offline, slow, panicking,
//! expiring entries). Timing tests run on tokio's paused clock, so they are deterministic and take no real time.
#![allow(non_snake_case)]
#![warn(unused_must_use)]

mod common;
mod contention;
mod expiry;
mod failures;
mod helpers;
mod panics;
mod quorum;
mod refresh;
mod unlock;
mod wire;
