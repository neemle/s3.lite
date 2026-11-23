use std::collections::HashMap;
use s3lite_types::cmd::ObjectInfo;
use crate::cmd::encryption_v1::decrypt_sse::is_single_part_sse_s3;

/// The single-part SSE-S3 objects of a batch: their index, and what the KMS needs to unseal their keys.
#[derive(Default)]
pub(super) struct SingleSealedObjects {
    pub(super) indexes: Vec<usize>,
    pub(super) metadata: Vec<HashMap<String, String>>,
    pub(super) buckets: Vec<String>,
    pub(super) names: Vec<String>,
}

impl SingleSealedObjects {
    /// We have to decrypt only ETags of SSE-S3 single-part objects.
    /// Therefore, we remember which objects (there index)
    /// in the current batch are single-part SSE-S3 objects.
    pub(super) fn collect(batch: &[ObjectInfo]) -> Self {
        let mut sealed = Self::default();
        for (index, object) in batch.iter().enumerate().filter(|(_, object)| is_single_part_sse_s3(object)) {
            sealed.indexes.push(index);
            sealed.metadata.push(object.user_defined.clone());
            sealed.buckets.push(object.bucket.clone());
            sealed.names.push(object.name.clone());
        }
        sealed
    }
}
