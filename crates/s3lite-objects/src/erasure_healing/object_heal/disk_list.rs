use crate::*;
use crate::prelude::Arc;

pub(super) type DiskList = Vec<Option<Arc<dyn StorageAPI>>>;
