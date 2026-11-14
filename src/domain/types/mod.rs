//! s3.lite-types (Z0): object/storage/topology vocabulary, xl.meta format types, errors. Old paths
//! (`cmd::*`) stay alive through re-export seams in `cmd/mod.rs`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub mod erasure_errors;
pub use erasure_errors::*;
pub mod typed_errors;
pub use typed_errors::*;
pub mod format_meta;
pub use format_meta::*;
pub mod last_minute;
pub use last_minute::*;
#[cfg(any())]
pub mod last_minute_gen;
pub mod batch_job_common_types;
pub use batch_job_common_types::*;
#[cfg(any())]
pub mod batch_job_common_types_gen;
pub mod hasher;
pub use hasher::*;
