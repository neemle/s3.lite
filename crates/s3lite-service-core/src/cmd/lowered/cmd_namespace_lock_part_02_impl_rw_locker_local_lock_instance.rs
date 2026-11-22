//! Items lowered out of `cmd/namespace_lock/part_02_impl_rw_locker_local_lock_instance` so that the crates form a DAG (services split, phase A).

use std::sync::Arc;
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use crate::cmd::Error;
use crate::cmd::LocalLockInstance;
use s3lite_types::reloc::locking::LockContext;
use crate::cmd::LockRequest;
use s3lite_types::cmd::OperationTimedOut;
use crate::cmd::Result;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_ctx::Ctx;
use async_trait::async_trait;

/// Why a lock could not be taken: the context was canceled, or the wait timed out.
pub fn lock_failure(ctx: &Ctx) -> Error {
    match ctx.err() {
        Some(error) if error == s3lite_ctx::CtxError::Canceled => error.into(),
        _ => OperationTimedOut {}.into(),
    }
}

impl LocalLockInstance {
    /// Takes the lock of every path in order; when one cannot be had, the ones taken so far are released again.
    pub async fn lock_all(&self, ctx: &Ctx, timeout: &DynamicTimeout, read_lock: bool) -> Result<LockContext> {
        let start = utc_now();
        for (taken, path) in self.paths.iter().enumerate() {
            let request = LockRequest { volume: &self.volume, path, read_lock, timeout: timeout.timeout() };
            if !self.ns.lock(ctx, &request).await {
                timeout.log_failure();
                self.unlock_first(taken, read_lock);
                return Err(lock_failure(ctx));
            }
        }
        timeout.log_success((utc_now() - start).to_std().unwrap_or_default());
        Ok(LockContext { ctx: ctx.clone(), cancel: Some(Arc::new(|| {})) })
    }

    /// Releases the locks of the first `count` paths.
    pub fn unlock_first(&self, count: usize, read_lock: bool) {
        for path in &self.paths[..count] {
            self.ns.unlock(&self.volume, path, read_lock);
        }
    }

    pub fn unlock_all(&self, lock_context: LockContext, read_lock: bool) {
        if let Some(cancel) = &lock_context.cancel {
            cancel();
        }
        self.unlock_first(self.paths.len(), read_lock);
    }
}

// TODO(port): runtime.Caller(n)/FuncForPC have no direct equivalent; reports the immediate
// caller's file:line via #[track_caller] and leaves the function name empty.
#[track_caller]
pub fn get_source(_n: usize) -> String {
    let loc = std::panic::Location::caller();
    let func_name = "";
    let filename = std::path::Path::new(loc.file())
        .file_name()
        .map_or_else(|| "<unknown>".to_string(), |f| f.to_string_lossy().to_string());
    let line_num = loc.line();

    format!("[{filename}:{line_num}:{func_name}()]")
}
