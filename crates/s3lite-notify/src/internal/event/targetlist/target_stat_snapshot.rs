
#[derive(Debug, Clone, Default)]
pub(crate) struct TargetStatSnapshot {
    // The number of concurrent async Send calls per targets
    pub current_send_calls: i64,
    // The number of total events per target
    pub total_events: i64,
    // The number of failed events per target
    pub failed_events: i64,
}
