use crate::*;
use crate::prelude::Arc;

pub(super) type DiskSet = Vec<Option<Arc<dyn StorageAPI>>>;
