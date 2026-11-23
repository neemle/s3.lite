use crate::internal::ioutil as xioutil;
use crate::cmd::xl_storage::{ByteRange, DeleteVersionReq, MetaTarget, SyncFileSource, VolumePath, XlStorage};
use s3lite_types::cmd::{
    CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, DiskMetrics, FileInfo,
    FileInfoVersions, ObjectPartInfo, RawFileInfo, RenameDataResp, RenameOptions, StatInfo,
    UpdateMetadataOpts, VolInfo,
};
use s3lite_types::domain::types::last_minute::{AccElem, LastMinuteLatency};
use s3lite_types::reloc::misc::{EMPTY_DISK_ID, must_get_uuid};
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use s3lite_rt::supervisor::spawn_supervised;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU64, Ordering};
use arc_swap::ArcSwap;
use s3lite_ctx::Ctx;
use crate::internal::{cachevalue, logger};
use crate::cmd::StorageMetric;
use crate::support::{context_canceled, erase_writer_lifetime, storage_log_always_if};
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StoragePath, VersionLoc,
};
use s3lite_types::cmd::storage_errors::{StorageError, os_err_to_file_err};
use anyhow::anyhow;
use std::collections::HashMap;
use std::future::Future;
use crate::admin_types;
use rand::RngExt;
use s3lite_time::Timestamp;
use crate::host::NsScanRequest;
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_types::cmd::endpoint::Endpoint;
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use crate::domain::kernel::pathx;
use crate::cmd::xl_storage_disk_id_check::done_func::DoneFunc;

/// One call of the drive that is tracked for its health and its metrics: the context to call with and the end of the
/// call, which reports the outcome.
pub(crate) struct TrackedCall<'a> {
    pub ctx: Ctx,
    pub(super) done: DoneFunc<'a>,
    pub(super) timeout: Duration,
}

impl TrackedCall<'_> {
/// Ends the call: the outcome of `result`, with the number of bytes it moved, goes to the health and the metrics.
    pub(crate) fn finish<T>(self, size: i64, result: Result<T>) -> Result<T> {
        self.end(size, result.as_ref().err());
        result
    }

/// Ends the call with the outcome `err` (none for a success).
    pub(crate) fn end(self, size: i64, err: Option<&Error>) {
        (self.done)(size, err);
    }

/// Runs `work` on a task of its own that is abandoned when the drive does not answer within its deadline, and ends
    /// the call with the size `size_of` finds in the outcome.
    pub(crate) async fn deadline<T, Fut>(
        self, size_of: impl FnOnce(&Result<T>) -> i64, work: impl FnOnce(Ctx) -> Fut + Send + 'static,
    ) -> Result<T>
    where
        T: Send + 'static,
        Fut: Future<Output = Result<T>> + Send + 'static,
    {
        let work_ctx = self.ctx.clone();
        let result = xioutil::with_deadline::<T, _, _>(self.ctx.to_token().clone(), self.timeout, move |_| work(work_ctx)).await;
        let size = size_of(&result);
        self.finish(size, result)
    }
}
