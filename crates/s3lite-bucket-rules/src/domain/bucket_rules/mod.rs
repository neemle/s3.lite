//! s3.lite-bucket-rules (Z0): lifecycle/replication/versioning/object-lock/cors/encryption rule engines
//! and the event name/rules vocabulary. Old paths (`internal::bucket::*`, `internal::event::*`) stay
//! alive through re-export seams.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub mod replication;
pub mod versioning;
pub mod cors;
