use crate::*;
use crate::prelude::Arc;
use s3lite_ports::ports::locking::RWLocker;

pub(super) type NamespaceLock = (Arc<dyn RWLocker>, LockContext);
