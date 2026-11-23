use std::time::Duration;
use crate::cmd::StorageMetric;

/// When a storage call started, how long it took and which call it was.
pub(super) struct FinishedCall {
    pub(super) metric: StorageMetric,
    pub(super) start_time: std::time::SystemTime,
    pub(super) duration: Duration,
}
