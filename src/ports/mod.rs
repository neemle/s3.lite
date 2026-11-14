//! Ports (traits) of the hexagonal architecture. M1.1: pure re-exports of the existing trait
//! definitions from their current homes; no code is moved yet (see M1.3).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub mod object;
pub mod storage;
pub mod locking;
pub mod iam;
pub mod kms;
pub mod events;
pub mod logging;
pub mod tier;
pub mod cluster;
pub mod context;
