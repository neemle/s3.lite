use s3lite_bucket_rules::internal::event::TargetID;
use std::collections::HashMap;
use crate::internal::event::targetlist::TargetStat;

// Stats is a collection of stats for multiple targets.
#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub total_events: i64, // Deprecated
    pub events_skipped: i64,
    pub current_queued_calls: i64, // Deprecated
    pub events_errors_total: i64,  // Deprecated
    pub current_send_calls: i64,   // Deprecated

    pub target_stats: HashMap<TargetID, TargetStat>,
}
