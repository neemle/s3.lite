use crate::prelude::*;

pub(super) type Lookup = dyn Fn() -> Result<ObjectInfo> + Send + Sync;
