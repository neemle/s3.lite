use crate::*;
use crate::prelude::*;
use crate::bucket_replication_stats::replication_stats::ReplicationStats;

/// The replication stats of the cluster nodes added up.
#[derive(Default)]
pub(super) struct ReplicationTotals {
    pub(super) stats: HashMap<String, BucketReplicationStat>,
    pub(super) replica_size: i64,
    pub(super) replica_count: i64,
    pub(super) replicated_size: i64,
    pub(super) replicated_count: i64,
    pub(super) failed: RTimedMetrics,
    pub(super) queued: InQueueMetric,
}

impl ReplicationTotals {
    pub(super) fn add_node(&mut self, bucket_stat: &BucketStats) {
        self.replica_size += bucket_stat.replication_stats.replica_size;
        self.replica_count += bucket_stat.replication_stats.replica_count;
        for node in &bucket_stat.queue_stats.nodes {
            self.queued = self.queued.merge(node.q_stats);
        }

        for (arn, stat) in &bucket_stat.replication_stats.stats {
            let merged = ReplicationStats::merge_target_stat(self.stats.get(arn), stat);
            self.stats.insert(arn.clone(), merged);
            self.replicated_size += stat.replicated_size;
            self.replicated_count += stat.replicated_count;
            self.failed = self.failed.merge(&stat.fail_stats);
        }
    }
}
