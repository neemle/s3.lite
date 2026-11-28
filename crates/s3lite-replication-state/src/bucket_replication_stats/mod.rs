//! PORT OF go-src/cmd/bucket-replication-stats.go (516 lines)

#![warn(unused_must_use)]

mod replication_mrf_counters;
mod replication_stats;
mod replication_stats_get_merge;
mod replication_stats_construction;
mod replication_totals;
mod rate_sum;
mod node_transfer_rates;
#[cfg(test)]
mod replication_stats_tests;

pub use replication_mrf_counters::ReplicationMRFCounters;
pub use replication_stats::ReplicationStats;
pub use replication_stats_construction::new_replication_stats;

