use crate::*;

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsErasureMultipartListing1 {
    // Identity is immutable at hash/uploadUUID. Check the hash before using even
    // a single source drive to exclude another bucket. Missing/bad identities must
    // fall back to the full metadata read; they cannot prove absence.
    fn multipart_identity(&self, file_info: &FileInfo, sha_dir: &str) -> (String, String, bool);
}

impl ErasureObjectsErasureMultipartListing1 for ErasureObjects {
    // Identity is immutable at hash/uploadUUID. Check the hash before using even
    // a single source drive to exclude another bucket. Missing/bad identities must
    // fall back to the full metadata read; they cannot prove absence.
    fn multipart_identity(&self, file_info: &FileInfo, sha_dir: &str) -> (String, String, bool) {
        let bucket = file_info.metadata.get(MULTIPART_META_BUCKET).cloned().unwrap_or_default();
        let object = file_info.metadata.get(MULTIPART_META_OBJECT).cloned().unwrap_or_default();
        let ok = !bucket.is_empty() && !object.is_empty() && is_valid_bucket_or_sys_name(self.sys(), &bucket) &&
            is_valid_object_prefix(&object) && self.get_multipart_sha_dir(&bucket, &object) == sha_dir;
        (bucket, object, ok)
    }
}
