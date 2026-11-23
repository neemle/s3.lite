use std::time::Duration;

// BatchJobExpireObject - object type
pub(crate) const BATCH_JOB_EXPIRE_OBJECT: &str = "object";

// BatchJobExpireDeleted - delete marker type
pub(crate) const BATCH_JOB_EXPIRE_DELETED: &str = "deleted";

pub(crate) const BATCH_EXPIRE_NAME: &str = "batch-expire.bin";

pub(crate) const BATCH_EXPIRE_FORMAT: u16 = 1;

pub(crate) const BATCH_EXPIRE_VERSION_V1: u16 = 1;

pub(crate) const BATCH_EXPIRE_VERSION: u16 = BATCH_EXPIRE_VERSION_V1;

pub(crate) const BATCH_EXPIRE_API_VERSION: &str = "v1";

pub(crate) const BATCH_EXPIRE_JOB_DEFAULT_RETRIES: i64 = 3;

pub(crate) const BATCH_EXPIRE_JOB_DEFAULT_RETRY_DELAY: Duration = Duration::from_millis(250);

/// The most versions a batch holds before it is sent to the expire workers: up to 10 objects/versions are expired
/// simultaneously.
pub(super) const EXPIRE_BATCH_SIZE: usize = 10;

// maxBatchRules maximum number of rules a batch-expiry job supports
pub const MAX_BATCH_RULES: usize = 50;
