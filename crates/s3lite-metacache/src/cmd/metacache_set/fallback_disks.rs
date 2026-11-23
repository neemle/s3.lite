use std::sync::Arc;
use s3lite_ports::ports::storage::StorageAPI;

// FallbackDisks are the disks that take over the walk of a failed disk.
pub(super) type FallbackDisks = Arc<std::sync::Mutex<Vec<Option<Arc<dyn StorageAPI>>>>>;
