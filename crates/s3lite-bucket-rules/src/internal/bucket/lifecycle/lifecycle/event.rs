use s3lite_time::Timestamp;
use crate::internal::bucket::lifecycle::lifecycle::zero_time;
use crate::internal::bucket::lifecycle::lifecycle::NONE_ACTION;
use crate::internal::bucket::lifecycle::lifecycle::Action;

/// Event contains a lifecycle action with associated info
#[derive(Debug, Clone)]
pub struct Event {
    pub action: Action,
    pub rule_id: String,
    pub due: Timestamp,
    pub noncurrent_days: isize,
    pub newer_noncurrent_versions: isize,
    pub storage_class: String,
}

impl Default for Event {
    fn default() -> Self {
        Event {
            action: NONE_ACTION,
            rule_id: String::new(),
            due: zero_time(),
            noncurrent_days: 0,
            newer_noncurrent_versions: 0,
            storage_class: String::new(),
        }
    }
}
