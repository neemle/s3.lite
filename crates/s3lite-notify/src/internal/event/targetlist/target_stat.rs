
// TargetStat is the stats of a single target.
#[derive(Debug, Clone, Default)]
pub struct TargetStat {
    pub current_send_calls: i64, // CurrentSendCalls is the number of concurrent async Send calls to all targets
    pub current_queue: usize,   // Populated if target has a store.
    pub total_events: i64,
    pub failed_events: i64, // Number of failed events per target
}
