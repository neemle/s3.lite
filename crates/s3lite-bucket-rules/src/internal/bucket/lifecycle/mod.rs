//! Go package `internal/bucket/lifecycle`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

mod action_string;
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

#[cfg(test)]
mod lifecycle_xml_tests;
#[cfg(test)]
mod lifecycle_eval_tests;
