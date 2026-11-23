use crate::*;

// What the lookup of the object to delete found.
pub(super) struct DeleteTarget {
    pub(super) info: ObjectInfo,
    pub(super) error: Option<s3lite_errkit::Shared>,
    // For delete marker replication, the version being replicated does not exist on disk.
    pub(super) version_found: bool,
}
