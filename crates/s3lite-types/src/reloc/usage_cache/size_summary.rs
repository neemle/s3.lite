use std::collections::HashMap;
use crate::reloc::usage_cache::ReplTargetSizeSummary;
use crate::reloc::usage_cache::TierStats;

#[derive(Debug, Clone, Default)]
pub struct SizeSummary {
    pub total_size: i64,
    pub versions: u64,
    pub delete_markers: u64,
    pub replicated_size: i64,
    pub replicated_count: i64,
    pub pending_size: i64,
    pub failed_size: i64,
    pub replica_size: i64,
    pub replica_count: i64,
    pub pending_count: u64,
    pub failed_count: u64,
    pub repl_target_stats: HashMap<String, ReplTargetSizeSummary>,
    pub tiers: HashMap<String, TierStats>,
}
