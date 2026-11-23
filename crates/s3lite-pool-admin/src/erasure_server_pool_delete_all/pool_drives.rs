use crate::prelude::*;
use crate::*;

// The drive handles that deleteAllDrives read, per pool.
pub type PoolDrives = Vec<Option<Arc<dyn StorageAPI>>>;
