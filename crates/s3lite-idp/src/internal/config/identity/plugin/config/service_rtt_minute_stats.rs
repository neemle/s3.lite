use s3lite_time::Timestamp;

#[derive(Clone, Default)]
pub(crate) struct ServiceRTTMinuteStats {
    pub stats_time: Timestamp,
    pub rtt_ms_sum: f64,
    pub max_rtt_ms: f64,
    pub success_request_count: i64,
    pub failed_request_count: i64,
}
