use crate::*;
use crate::prelude::Arc;

pub(super) type DiskSlots = Vec<Option<Arc<dyn StorageAPI>>>;
