//! Layered `cmd` namespace of this crate (technique E3 of the workspace split plan): the Go package `cmd` is one
//! namespace, so the moved stems keep their `use super::*;` and find the names of the lower crates and the few helpers
//! they used to take from sibling stems here, exactly as they found them in the monolith.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

// Names the stems of this crate used to get from sibling stems of `cmd` that live in lower crates or in the env hook
// (private `use`: visible to the child modules through their `use super::*`, not re-exported).
use crate::env::{authentication_failed, GatewayCtx};
use s3lite_ctx::Ctx;
use s3lite_gostd::vendor::errors::OwnedErr;
use s3lite_kernel::domain::kernel::miscutil::UTCNow;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_sysio::fsmode::FileMode;
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_types::reloc::iam::*;

pub mod ftp_server;
pub mod ftp_server_driver;
pub mod sftp_server;
pub mod sftp_session;
pub mod sftp_server_driver;
pub use ftp_server::*;
pub use ftp_server_driver::*;
pub use sftp_server::*;
pub use sftp_server_driver::*;

// TODO(port): runtime.Caller(n)/FuncForPC have no direct equivalent; reports the immediate
// caller's file:line via #[track_caller] and leaves the function name empty.
#[track_caller]
pub(crate) fn getSource(n: usize) -> String {
    let loc = std::panic::Location::caller();
    let filename = std::path::Path::new(loc.file())
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_else(|| "<unknown>".to_string());
    format!("[{}:{}:{}()]", filename, loc.line(), "")
}

/// sftpLogOnceIf logs an SFTP subsystem error once per `id`.
pub(crate) fn sftpLogOnceIf(ctx: &Ctx, err: impl s3lite_logger::internal::logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    s3lite_logger::internal::logger::LogOnceIf(ctx, "sftp", err, id, errKind);
}
