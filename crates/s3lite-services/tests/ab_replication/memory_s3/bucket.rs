use std::collections::BTreeMap;
use crate::memory_s3::stored_version::StoredVersion;

#[derive(Default)]
pub(super) struct Bucket {
    pub(super) versioned: bool,
    /// Per key, the versions newest first.
    pub(super) objects: BTreeMap<String, Vec<StoredVersion>>,
}
