use crate::{BatchJobNotification, BatchJobRetry};
use serde::{Deserialize, Serialize};
use crate::batch_rotate::batch_key_rotate_filter::BatchKeyRotateFilter;

// BatchJobKeyRotateFlags various configurations for replication job definition currently includes
// - filter
// - notify
// - retry
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BatchJobKeyRotateFlags {
    #[serde(rename = "filter", default)]
    pub filter: BatchKeyRotateFilter,
    #[serde(rename = "notify", default)]
    pub notify: BatchJobNotification,
    #[serde(rename = "retry", default)]
    pub retry: BatchJobRetry,
}
