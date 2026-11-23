use crate::*;
use crate::prelude::Arc;

pub(super) type DiskWithInfo = (Option<Arc<dyn StorageAPI>>, DiskInfo);
