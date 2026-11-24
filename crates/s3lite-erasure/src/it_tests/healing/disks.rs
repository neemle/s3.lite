use s3lite_ports::ports::storage::StorageAPI;
use std::sync::Arc;

pub(super) type Disks = Vec<Option<Arc<dyn StorageAPI>>>;
