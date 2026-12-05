//! Shared helpers of the golden tests: fixture lookup, archive extraction (files) and the erasure object reader.
#![allow(dead_code, unused_imports)]
mod compat;
mod erasure;
mod files;
pub use compat::*;
pub use erasure::*;
pub use files::*;
