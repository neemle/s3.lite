//! PORT OF go-src/cmd/bucket-stats.go (436 lines)

#![warn(unused_must_use)]

mod replication_latency;
mod bucket_stats_map;
mod bucket_stats;
mod bucket_replication_stats;
mod bucket_replication;
mod bucket_replication_stat;
mod r_metric_name;
mod constants;
mod repl_q_node_stats;
mod replication_queue_stats;

pub use replication_latency::ReplicationLatency;
pub use bucket_stats_map::BucketStatsMap;
pub use bucket_stats::BucketStats;
pub use bucket_replication_stats::BucketReplicationStats;
pub use bucket_replication::new_bucket_replication_stats;
pub use bucket_replication_stat::BucketReplicationStat;
pub use r_metric_name::RMetricName;
pub use constants::{LARGE, SMALL, TOTAL};
pub use repl_q_node_stats::ReplQNodeStats;
pub use replication_queue_stats::ReplicationQueueStats;
pub use crate::reloc::replication::ReplicationLastMinute;
pub use crate::reloc::replication::ReplicationLastHour;
