//! s3lite-ilm: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace (services split).
use s3lite_types::cmd::*;
use s3lite_types::reloc::ilm::*;

mod bucket_lifecycle_audit;
pub use bucket_lifecycle_audit::*;
mod bucket_lifecycle_incomplete;
mod ilm_config;
mod lceventsrc_string;
mod restore_attempt;
pub use restore_attempt::*;
mod restore_stage;
pub use restore_stage::*;
