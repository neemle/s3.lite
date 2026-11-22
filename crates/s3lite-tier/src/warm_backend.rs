//! PORT OF go-src/cmd/warm-backend.go (159 lines). The WarmBackend port, its option / error vocabulary and
//! checkWarmBackend live in the crate `s3lite-ports` (W3 phase 3); `newWarmBackend` stays here because it instantiates
//! the concrete tier adapters (S3, Azure, GCS, remote server) of this crate and logs through the global context.
#![warn(unused_must_use)]
use s3lite_admin_types as admin_types;
pub use s3lite_ports::cmd::warm_backend::*;
