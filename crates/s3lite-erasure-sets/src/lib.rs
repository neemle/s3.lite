//! s3lite-erasure-sets: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

pub mod erasure_sets;
pub use erasure_sets::*;
