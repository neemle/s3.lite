use crate::prelude::*;
use crate::*;
use crate::erasure_multipart::stale_upload_cleaner::StaleUploadCleaner;

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsErasureMultipart3 {
    // Remove the old multipart uploads on the given disk.
    async fn cleanup_stale_uploads_on_disk(&self, disk: Arc<dyn StorageAPI>);
}

impl ErasureObjectsErasureMultipart3 for ErasureObjects {
    // Remove the old multipart uploads on the given disk.
    async fn cleanup_stale_uploads_on_disk(&self, disk: Arc<dyn StorageAPI>) {
        StaleUploadCleaner { set: self, drive_path: disk.endpoint().path.clone(), sleeper: self.deps.scanner.delete_multipart_cleanup_sleeper.clone(), xl: self.deps.xl.clone(), disk }.run().await;
    }
}
