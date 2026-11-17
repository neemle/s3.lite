//! Domain tree of the crate: mirrors the monolith layout so the moved files keep their `crate::domain::...` paths.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

// consumed lower crate, re-declared under its old path
pub use s3lite_kernel::domain::kernel;
pub mod policy;
