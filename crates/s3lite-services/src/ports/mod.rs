#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
//! Ports of the hexagonal architecture: the traits live in `s3lite-ports`; `cluster` names the concrete peer clients
//! and the notification system of this crate.
pub use s3lite_ports::ports::{object, storage, locking, iam, kms, events, logging, tier, context, dns};
pub mod cluster;
