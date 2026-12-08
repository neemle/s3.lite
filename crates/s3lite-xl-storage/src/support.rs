//! Small helpers the drive stems used to take from sibling stems of the root `cmd` namespace: context-cancelled test,
//! the subsystem log wrappers, the scanner-channel and format-file helpers and the lifetime erasure of the
//! reference-shaped `WalkDir` parameter. Crate-private; the stems find them through the private `use` lines of
//! [`crate::cmd`].
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use s3lite_types::cmd::storage_errors::os_err_to_file_err;
use s3lite_logger::internal::logger::{self, Subsys};
use tokio::sync::mpsc;

/// contextCanceled returns whether a context is canceled.
pub(crate) fn context_canceled(ctx: &Ctx) -> bool {
    ctx.is_cancelled()
}

pub(crate) fn storage_log_once_if(ctx: &Ctx, error: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    logger::subsys_log_once_if(ctx, Subsys::STORAGE, error, id, err_kind);
}

pub(crate) fn storage_log_always_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_always_if(ctx, Subsys::STORAGE, error, err_kind);
}

pub(crate) fn internal_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_if(ctx, Subsys::INTERNAL, error, err_kind);
}

pub(crate) fn bug_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_if(ctx, Subsys::INTERNAL, error, err_kind);
}

/// Closes (drops) the sender of a scanner updates channel.
pub(crate) fn close_updates<T>(updates: Option<mpsc::Sender<T>>) {
    s3lite_kernel::internal::ioutil::safe_close(updates);
}

/// Reads `<export>/<sys>/format.json` as it is.
pub(crate) fn read_format_file(
    export: &str,
    sys_dirs: &s3lite_kernel::domain::kernel::sysdirs::SysDirs,
) -> anyhow::Result<(Vec<u8>, std::fs::Metadata)> {
    let path = s3lite_kernel::domain::kernel::pathjoin::path_join(&[
        export,
        sys_dirs.meta(),
        s3lite_types::domain::types::format_meta::FORMAT_CONFIG_FILE,
    ]);
    s3lite_kernel::internal::ioutil::read_file_with_file_info(&path)
}

// Lifetime erasure for the Box<dyn ..> parameter of the inherent WalkDir (the reference has no borrow checker here).
// The callee only uses the box for the duration of the awaited call. (The remote drive of the root crate carries the
// same helper.)
pub(crate) fn erase_writer_lifetime<'a>(
    w: &'a mut (dyn tokio::io::AsyncWrite + Unpin + Send),
) -> Box<dyn tokio::io::AsyncWrite + Unpin + Send> {
    let boxed: Box<dyn tokio::io::AsyncWrite + Unpin + Send + 'a> = Box::new(w);
    // SAFETY(port): the box does not outlive the awaited call, see above.
    unsafe { std::mem::transmute(boxed) }
}

/// osErrToFileErr of an error that is there: the storage error the drive reports for an OS error. The mapping answers
/// nothing only when it is given no error, so for an error it always answers one.
pub(crate) fn file_err(error: anyhow::Error) -> anyhow::Error {
    os_err_to_file_err(Some(error)).expect("the mapping of an OS error always answers an error")
}
