//! Files are glob re-exported into one namespace.
#![warn(unused_must_use)]

mod and;
pub use and::*;
mod datatypes;
pub use datatypes::*;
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

#[cfg(test)]
mod replication_tests;
