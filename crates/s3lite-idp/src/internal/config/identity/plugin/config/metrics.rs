
// Metrics contains metrics about the authentication plugin service.
#[derive(Clone, Default)]
pub struct Metrics {
    pub last_reachable_secs: f64,
    pub last_unreachable_secs: f64,

    // Last whole minute stats
    pub total_requests: i64,
    pub failed_requests: i64,
    pub avg_succ_rtt_ms: f64,
    pub max_succ_rtt_ms: f64,
}
