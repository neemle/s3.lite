use crate::prelude::*;

pub const POOL_META_NAME: &str = "pool.bin";

// How long the resume of a decommission waits for the cluster to stabilize.
pub(super) const DECOMMISSION_RESUME_SETTLE: Duration = Duration::from_secs(3 * 60);

pub const POOL_META_FORMAT: u16 = 1;

pub const POOL_META_VERSION_V1: i32 = 1;

pub const POOL_META_VERSION: i32 = POOL_META_VERSION_V1;
