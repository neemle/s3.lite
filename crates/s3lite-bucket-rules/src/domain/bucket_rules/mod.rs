//! s3.lite-bucket-rules (Z0): lifecycle/replication/versioning/object-lock/cors/encryption rule engines
//! and the event name/rules vocabulary. Old paths (`internal::bucket::*`, `internal::event::*`) stay
//! alive through re-export seams.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

pub mod replication;
pub mod versioning;
pub mod cors;
