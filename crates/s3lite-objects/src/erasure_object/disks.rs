use crate::*;
use crate::prelude::Arc;

pub(super) type Disks = [Option<Arc<dyn StorageAPI>>];
