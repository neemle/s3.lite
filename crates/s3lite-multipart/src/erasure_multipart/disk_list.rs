use crate::prelude::*;
use crate::*;

pub(crate) type DiskList = Vec<Option<Arc<dyn StorageAPI>>>;
