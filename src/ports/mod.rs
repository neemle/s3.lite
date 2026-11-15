//! Ports (traits) of the hexagonal architecture. Every module except `cluster` is a one-line facade over the crate
//! `s3lite-ports` (`pub use s3lite_ports::ports::<m>::*;`); `cluster` stays here because the peer clients and the
//! notification system it names are still concrete structs of the root crate.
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
pub mod dns;
