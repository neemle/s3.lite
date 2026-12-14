//! Layered `cmd` namespace of this crate (technique E3 of the workspace split plan): the package `cmd` is one
//! namespace, so the moved stems keep their `use super::*;` and find the names of the lower crates here, exactly as
//! they found them in the monolith.
#![warn(unused_must_use)]

// Names the stems of this crate used to get from sibling stems of `cmd` that live in lower crates (private `use`:
// visible to the child modules through their `use super::*`, not re-exported).


mod support;
pub mod metacache;
pub(crate) mod metacache_bucket;
pub(crate) mod metacache_entries;
pub(crate) mod metacache_gen;
pub(crate) mod metacache_manager;
pub(crate) mod metacache_marker;
pub mod metacache_set;
pub(crate) mod metacache_set_gen;
pub(crate) mod metacache_stream;

#[cfg(test)]
#[path = "cache_protocol_tests.rs"]
mod cache_protocol_tests;
#[cfg(test)]
#[path = "cache_lifecycle_tests.rs"]
mod cache_lifecycle_tests;
#[cfg(test)]
#[path = "listing_fixtures_tests.rs"]
mod listing_fixtures_tests;
#[cfg(test)]
#[path = "marker_id_tests.rs"]
mod marker_id_tests;

pub use metacache::*;
pub use metacache_bucket::*;
pub use metacache_entries::*;
pub use metacache_gen::*;
pub use metacache_manager::*;
pub use metacache_marker::*;
pub use metacache_set::*;
pub use metacache_stream::*;
