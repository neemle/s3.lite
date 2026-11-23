use std::sync::Arc;
use s3lite_ports::ports::storage::StorageAPI;

// Disk is a drive of the set; None for a drive that is not there.
pub(super) type Disk = Option<Arc<dyn StorageAPI>>;
