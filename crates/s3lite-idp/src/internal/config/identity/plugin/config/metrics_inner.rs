use s3lite_time::Timestamp;
use crate::internal::config::identity::plugin::config::ServiceRTTMinuteStats;

pub(crate) struct MetricsInner {
    pub last_check_success: Timestamp,
    pub last_check_failure: Timestamp,
    pub last_full_minute: ServiceRTTMinuteStats,
    pub current_minute: ServiceRTTMinuteStats,
}

impl MetricsInner {
// Assumes the caller has h.Lock()'ed
    pub(crate) fn update_last_full_minute(&mut self, curr_req_minute: Timestamp) {
        // Assumes the caller has h.Lock()'ed
        self.last_full_minute = self.current_minute.clone();
        self.current_minute = ServiceRTTMinuteStats {
            stats_time: curr_req_minute,
            ..Default::default()
        };
    }
}
