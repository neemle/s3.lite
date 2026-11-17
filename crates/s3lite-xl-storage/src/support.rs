//! Small helpers the drive stems used to take from sibling stems of the root `cmd` namespace: context-cancelled test,
//! the subsystem log wrappers, the scanner-channel and format-file helpers and the lifetime erasure of the Go-shaped
//! `WalkDir` parameter. Crate-private; the stems find them through the private `use` lines of [`crate::cmd`].
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use s3lite_logger::internal::logger::{self, Subsys};
use tokio::sync::mpsc;

/// contextCanceled returns whether a context is canceled.
pub(crate) fn contextCanceled(ctx: &Ctx) -> bool {
    ctx.is_cancelled()
}

pub(crate) fn storageLogOnceIf(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    logger::SubsysLogOnceIf(ctx, Subsys::STORAGE, err, id, errKind);
}

pub(crate) fn storageLogAlwaysIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    logger::SubsysLogAlwaysIf(ctx, Subsys::STORAGE, err, errKind);
}

pub(crate) fn internalLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    logger::SubsysLogIf(ctx, Subsys::INTERNAL, err, errKind);
}

pub(crate) fn bugLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    logger::SubsysLogIf(ctx, Subsys::INTERNAL, err, errKind);
}

/// Closes (drops) the sender of a scanner updates channel.
pub(crate) fn closeUpdates<T>(updates: Option<mpsc::Sender<T>>) {
    s3lite_kernel::internal::ioutil::SafeClose(updates);
}

/// Reads `<export>/<sys>/format.json` as it is.
pub(crate) fn readFormatFile(
    export: &str,
    sys: &s3lite_kernel::domain::kernel::sysdirs::SysDirs,
) -> anyhow::Result<(Vec<u8>, std::fs::Metadata)> {
    let path = s3lite_kernel::domain::kernel::pathjoin::pathJoin(&[
        export,
        sys.meta(),
        s3lite_types::domain::types::format_meta::formatConfigFile,
    ]);
    s3lite_kernel::internal::ioutil::ReadFileWithFileInfo(&path)
}

// Lifetime erasure for the Box<dyn ..> parameter of the inherent WalkDir (Go has no borrow checker here). The callee
// only
// uses the box for the duration of the awaited call. (The remote drive of the root crate carries the same helper.)
pub(crate) fn erase_writer_lifetime<'a>(
    w: &'a mut (dyn tokio::io::AsyncWrite + Unpin + Send),
) -> Box<dyn tokio::io::AsyncWrite + Unpin + Send> {
    let b: Box<dyn tokio::io::AsyncWrite + Unpin + Send + 'a> = Box::new(w);
    // SAFETY(port): the box does not outlive the awaited call, see above.
    unsafe { std::mem::transmute(b) }
}
