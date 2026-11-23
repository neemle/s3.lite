use crate::prelude::*;
use crate::*;
use std::sync::atomic::{AtomicI64, Ordering};
use s3lite_ctx::Ctx;
use crate::erasure_multipart_listing::constants::MULTIPART_SCAN_ENTRY_LIMIT;
use crate::erasure_multipart_listing::multipart_scan::MultipartScan;

pub async fn start_multipart_scan(slots: &'static tokio::sync::Semaphore, ctx: &Ctx, preflight: bool) -> Result<Arc<MultipartScan>> {
    // select { case multipartScanSlots <- struct{}{}: ... case <-ctx.Done(): ... default: ... }
    match slots.try_acquire() {
        Ok(permit) => permit.forget(),
        Err(_) => {
            if let Some(error) = ctx.err() {
                return Err(error.into());
            }
            return Err(SlowDown {}.into());
        }
    }
    let ctx = ctx.with_timeout(Duration::from_secs(30)); let cancel = ctx.clone();
    let scan = MultipartScan {
        ctx: ctx,
        cancel: cancel,
        preflight: preflight,
        slots,
        metadata_slots: tokio::sync::Semaphore::new(MULTIPART_METADATA_SCAN_CONCURRENCY),
        remaining: AtomicI64::new(0),
        sets: parking_lot::Mutex::new(Vec::new()),
    };
    scan.remaining.store(MULTIPART_SCAN_ENTRY_LIMIT, Ordering::SeqCst);
    Ok(Arc::new(scan))
}

// Only the absence of both fields identifies the historical format. Empty,
// partial or invalid identities must not hide a damaged new upload as legacy.
pub fn multipart_legacy_identity(file_info: &FileInfo) -> bool {
    let bucket_present = file_info.metadata.contains_key(MULTIPART_META_BUCKET);
    let object_present = file_info.metadata.contains_key(MULTIPART_META_OBJECT);
    !bucket_present && !object_present
}

// scanStoredMultipartUploads reads the open uploads of `bucket` from the drives of the given sets (pool, set index and
// the set). The scan budget and the admission slot are those of one request (see startMultipartScan).
pub async fn scan_stored_multipart_uploads(slots: &'static tokio::sync::Semaphore, ctx: &Ctx, bucket: &str, sets: &[(i64, i64, &ErasureObjects)]) -> Result<Vec<MultipartInfo>> {
    let scan = start_multipart_scan(slots, ctx, false).await?;
    let mut all: Vec<MultipartInfo> = Vec::new();
    let mut failure: Option<Error> = None;
    for (pool, set, erasure_set) in sets {
        match erasure_set.scan_multipart_uploads(&scan, bucket, *pool, *set).await {
            Ok(mut uploads) => all.append(&mut uploads),
            Err(err) => {
                failure = Some(err);
                break;
            }
        }
    }
    scan.close();
    failure.map_or(Ok(all), Err)
}
