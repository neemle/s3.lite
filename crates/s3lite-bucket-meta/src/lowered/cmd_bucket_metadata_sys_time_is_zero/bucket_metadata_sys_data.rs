use crate::cmd::BucketMetadata;
use std::collections::HashMap;

// BucketMetadataSysData is the state guarded by the embedded sync.RWMutex of BucketMetadataSys.
// TODO(port): Go embeds sync.RWMutex next to the fields; Rust folds the guarded fields into the lock.
#[derive(Default)]
pub struct BucketMetadataSysData {
    pub initialized: bool,
    pub metadata_map: HashMap<String, BucketMetadata>,
    // loadFailed records real buckets whose metadata has never been loaded
    // successfully because the startup load or a refresh failed. They are
    // absent from metadataMap even though the subsystem is initialized, and
    // without this bit a resident-only lookup could not tell them apart from a
    // name that is not a bucket at all. It never holds a resident bucket, is
    // bounded by the number of failed loads, and is empty in normal operation.
    pub load_failed: HashMap<String, ()>,
}

impl BucketMetadataSysData {
// noteLoadFailure and clearLoadFailure maintain loadFailed; both expect the
    // caller to hold sys.Lock. A bucket that is resident keeps its last loaded
    // metadata through a failed refresh, exactly like every other bucket
    // configuration, so the set only ever holds non-resident buckets.
    pub fn note_load_failure(&mut self, bucket: &str) {
        if !self.metadata_map.contains_key(bucket) {
            self.load_failed.insert(bucket.to_string(), ());
        }
    }

pub fn clear_load_failure(&mut self, bucket: &str) { self.load_failed.remove(bucket); }
}
