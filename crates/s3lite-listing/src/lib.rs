//! s3lite-listing: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

pub mod metacache_set;
pub use metacache_set::*;
pub mod metacache_walk_gen;
pub use metacache_walk_gen::*;
