//! Go package `internal/bucket/lifecycle`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod action_string;
pub use action_string::*;
mod and;
pub use and::*;
mod delmarker_expiration;
pub use delmarker_expiration::*;
mod error;
pub use error::*;
mod evaluator;
pub use evaluator::*;
mod expiration;
pub use expiration::*;
mod filter;
pub use filter::*;
mod lifecycle;
pub use lifecycle::*;
mod noncurrentversion;
pub use noncurrentversion::*;
mod prefix;
pub use prefix::*;
mod rule;
pub use rule::*;
mod tag;
pub use tag::*;
mod transition;
pub use transition::*;
