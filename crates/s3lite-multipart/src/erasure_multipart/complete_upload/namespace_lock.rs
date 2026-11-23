use crate::prelude::*;
use crate::*;
use s3lite_ports::ports::locking::RWLocker;

pub type NamespaceLock = (Arc<dyn RWLocker>, LockContext);
