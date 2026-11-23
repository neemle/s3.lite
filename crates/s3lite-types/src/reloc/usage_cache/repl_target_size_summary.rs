
// replTargetSizeSummary holds summary of replication stats by target
#[derive(Debug, Clone, Default)]
pub struct ReplTargetSizeSummary {
    pub replicated_size: i64,
    pub replicated_count: i64,
    pub pending_size: i64,
    pub failed_size: i64,
    pub pending_count: u64,
    pub failed_count: u64,
}
