use crate::*;
use crate::prelude::Arc;

// The drives a set listing asks, in order, and the ones it falls back to when those disagree.
pub(super) struct ListingDisks {
    pub(super) disks: Vec<Option<Arc<dyn StorageAPI>>>,
    pub(super) fallback_disks: Vec<Option<Arc<dyn StorageAPI>>>,
    pub(super) listing_quorum: i32,
}
