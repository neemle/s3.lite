//! Small helpers the engine stems used to take from sibling stems of the root `cmd` namespace (context test, the
//! subsystem log wrappers, error-list helpers). Crate-private; the stems find them through the private `use` lines of
//! [`crate::cmd`].
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use s3lite_logger::internal::logger::{self, Subsys};

/// contextCanceled returns whether a context is canceled.
pub(crate) fn contextCanceled(ctx: &Ctx) -> bool {
    ctx.is_cancelled()
}

pub(crate) fn bugLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    logger::SubsysLogIf(ctx, Subsys::INTERNAL, err, errKind);
}

pub(crate) fn bootLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    logger::SubsysLogIf(ctx, Subsys::BOOTSTRAP, err, errKind);
}

/// IsErr returns whether given error is exact error.
pub(crate) fn IsErr(err: &anyhow::Error, errs: &[&dyn s3lite_gostd::vendor::errors::ErrTarget]) -> bool {
    errs.iter().any(|e| e.matches_err(err))
}

/// IsErrIgnored returns whether given error is ignored or not.
pub(crate) fn IsErrIgnored(err: &anyhow::Error, ignoredErrs: &[&dyn s3lite_gostd::vendor::errors::ErrTarget]) -> bool {
    IsErr(err, ignoredErrs)
}

/// Depending on the disk type network or local, initialize storage API (the root installs the adapters).
pub(crate) fn newStorageAPI(
    endpoint: s3lite_types::cmd::Endpoint,
    opts: crate::env::storageOpts,
) -> anyhow::Result<std::sync::Arc<dyn s3lite_ports::cmd::StorageAPI>> {
    crate::env::env().new_storage_api(endpoint, opts)
}

/// renameAll renames a file or directory, creating the destination parents (the root installs the drive's
/// reliable rename).
pub(crate) fn renameAll(src: &str, dst: &str, base_dir: &str) -> anyhow::Result<()> {
    crate::env::env().rename_all(src, dst, base_dir)
}
