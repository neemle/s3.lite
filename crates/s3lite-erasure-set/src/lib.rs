//! s3lite-erasure-set: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

pub mod erasure;
pub use erasure::*;
pub mod erasure_common;
pub use erasure_common::*;
pub mod erasure_healing;
pub use erasure_healing::*;
pub mod erasure_multipart;
pub use erasure_multipart::*;
pub mod erasure_object;
pub use erasure_object::*;
