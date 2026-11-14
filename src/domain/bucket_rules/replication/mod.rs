//! Go package `internal/bucket/replication`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

mod and;
pub use and::*;
mod datatypes;
pub use datatypes::*;
#[cfg(any())] // msgp-generated serializer: replace with serde/rmp derive on the types
mod datatypes_gen;
#[cfg(any())] // msgp-generated serializer: replace with serde/rmp derive on the types
pub use datatypes_gen::*;
mod destination;
pub use destination::*;
mod error;
pub use error::*;
mod filter;
pub use filter::*;
mod replication;
pub use replication::*;
mod rule;
pub use rule::*;
mod sourceselectioncriteria;
pub use sourceselectioncriteria::*;
mod tag;
pub use tag::*;
