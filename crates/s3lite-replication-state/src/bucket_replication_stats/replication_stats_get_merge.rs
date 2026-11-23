use crate::*;
use crate::prelude::*;
use chrono::{DateTime, Utc};
use std::sync::atomic::Ordering;
use crate::internal::bucket::replication;
use crate::bucket_replication_stats::replication_stats::ReplicationStats;
use crate::bucket_replication_stats::replication_stats_construction::target_transfer_stats;
use crate::bucket_replication_stats::replication_totals::ReplicationTotals;
use crate::bucket_replication_stats::node_transfer_rates::NodeTransferRates;

impl ReplicationStats {
    pub async fn get_all_latest(&self, buckets_usage: &HashMap<String, BucketUsageInfo>) -> Option<HashMap<String, BucketStats>> {
        // if r == nil { return nil }
        let peer_bucket_stats_list = self.app.notify.notification_sys.get_cluster_all_bucket_stats(&GLOBAL_CONTEXT).await;
        let mut buckets_replication_stats: HashMap<String, BucketStats> = HashMap::with_capacity(buckets_usage.len());

        for bucket in buckets_usage.keys() {
            let mut bucket_stats: Vec<BucketStats> = vec![BucketStats::default(); peer_bucket_stats_list.len()];
            for (i, peer_bucket_stats) in peer_bucket_stats_list.iter().enumerate() {
                let bucket_stat = match peer_bucket_stats.stats.get(bucket) {
                    Some(bucket_stats) => bucket_stats,
                    None => continue,
                };
                bucket_stats[i] = bucket_stat.clone();
            }
            buckets_replication_stats.insert(bucket.clone(), self.calculate_bucket_replication_stats(bucket, bucket_stats));
        }
        Some(buckets_replication_stats)
    }

    pub fn calculate_bucket_replication_stats(&self, bucket: &str, bucket_stats: Vec<BucketStats>) -> BucketStats {
        // if r == nil { return BucketStats{ReplicationStats: BucketReplicationStats{Stats: make(..)}, QueueStats: ReplicationQueueStats{}, ProxyStats: ProxyMetric{}} }
        let mut queue_stats = ReplicationQueueStats::default();
        for stat in &bucket_stats {
            queue_stats.nodes.extend(stat.queue_stats.nodes.iter().cloned());
        }
        queue_stats.uptime = utc_now().timestamp() - DateTime::<Utc>::from(*self.app.life.boot_time).timestamp();

        let mut proxy_stats = ProxyMetric::default();
        for stat in &bucket_stats {
            proxy_stats.add(stat.proxy_stats.clone());
        }
        let merged = BucketStats { replication_stats: Self::merge_replication_stats(&bucket_stats), queue_stats, proxy_stats, ..Default::default() };
        self.remember_most_recent(bucket, &merged);
        merged
    }

    /// Accumulates the replication stats of the cluster nodes.
    pub(super) fn merge_replication_stats(bucket_stats: &[BucketStats]) -> BucketReplicationStats {
        let mut totals = ReplicationTotals::default();
        for bucket_stat in bucket_stats {
            totals.add_node(bucket_stat);
        }
        BucketReplicationStats {
            stats: totals.stats,
            q_stat: totals.queued,
            replica_size: totals.replica_size,
            replica_count: totals.replica_count,
            replicated_size: totals.replicated_size,
            replicated_count: totals.replicated_count,
            failed: totals.failed.to_metric(),
            ..Default::default()
        }
    }

    /// The stat of a target with the stat of a node added.
    pub(super) fn merge_target_stat(known: Option<&BucketReplicationStat>, stat: &BucketReplicationStat) -> BucketReplicationStat {
        let known = known.cloned().unwrap_or_else(|| BucketReplicationStat { xfer_rate_lrg: Box::new(new_xfer_stats()), xfer_rate_sml: Box::new(new_xfer_stats()), ..Default::default() });
        let fail_stats = stat.fail_stats.merge(&known.fail_stats);
        BucketReplicationStat {
            failed: fail_stats.to_metric(),
            fail_stats,
            replicated_size: stat.replicated_size + known.replicated_size,
            replicated_count: stat.replicated_count + known.replicated_count,
            latency: stat.latency.merge(&known.latency),
            xfer_rate_lrg: Box::new(known.xfer_rate_lrg.merge(&stat.xfer_rate_lrg)),
            xfer_rate_sml: Box::new(known.xfer_rate_sml.merge(&stat.xfer_rate_sml)),
            ..Default::default()
        }
    }

    pub(super) fn remember_most_recent(&self, bucket: &str, stats: &BucketStats) {
        let mut most_recent_stats = self.most_recent_stats_mu.lock();
        if most_recent_stats.stats.is_empty() {
            *most_recent_stats = BucketStatsMap { stats: HashMap::with_capacity(1), timestamp: utc_now(), ..Default::default() };
        }
        if !stats.replication_stats.stats.is_empty() {
            most_recent_stats.stats.insert(bucket.to_string(), stats.clone());
        }
        most_recent_stats.timestamp = utc_now();
    }

    // get the most current of in-memory replication stats  and data usage info from crawler.
    pub async fn get_latest_replication_stats(&self, bucket: &str) -> BucketStats {
        // if r == nil { return s }
        let bucket_stats = self.app.notify.notification_sys.get_cluster_bucket_stats(&GLOBAL_CONTEXT, bucket).await;
        self.calculate_bucket_replication_stats(bucket, bucket_stats)
    }

    pub fn inc_q(&self, bucket: &str, size: i64, _is_delete_repl: bool, _op_type: replication::Type) {
        let mut queue = self.q_cache.rw_mutex.write();
        {
            let stats = queue.bucket_stats.entry(bucket.to_string()).or_insert_with(new_in_queue_stats);
            stats.now_bytes.fetch_add(size, Ordering::SeqCst);
            stats.now_count.fetch_add(1, Ordering::SeqCst);
        }
        queue.sr_queue_stats.now_bytes.fetch_add(size, Ordering::SeqCst);
        queue.sr_queue_stats.now_count.fetch_add(1, Ordering::SeqCst);
    }

    pub fn dec_q(&self, bucket: &str, size: i64, _is_del_marker: bool, _op_type: replication::Type) {
        let mut queue = self.q_cache.rw_mutex.write();
        {
            let stats = queue.bucket_stats.entry(bucket.to_string()).or_insert_with(new_in_queue_stats);
            stats.now_bytes.fetch_add(-1 * size, Ordering::SeqCst);
            stats.now_count.fetch_add(-1, Ordering::SeqCst);
        }

        queue.sr_queue_stats.now_bytes.fetch_add(-1 * size, Ordering::SeqCst);
        queue.sr_queue_stats.now_count.fetch_add(-1, Ordering::SeqCst);
    }

    // incProxy increments proxy metrics for proxied calls
    pub fn inc_proxy(&self, bucket: &str, api: ReplProxyAPI, is_err: bool) {
        // if r != nil {
        self.p_cache.inc(bucket, api, is_err);
        // }
    }

    pub fn get_proxy_stats(&self, bucket: &str) -> ProxyMetric {
        // if r == nil { return ProxyMetric{} }
        self.p_cache.get_bucket_stats(bucket)
    }
}

impl ReplicationStats {
    /// getNodeQueueStats returns replication operational stats at the node level
    pub fn get_node_queue_stats(&self, bucket: &str) -> ReplQNodeStats {
        let mut stats = ReplQNodeStats {
            node_name: self.host.node.local_node_name(),
            uptime: utc_now().timestamp() - chrono::DateTime::<chrono::Utc>::from(*self.app.life.boot_time).timestamp(),
            active_workers: self.app.repl.stats_now().map_or_default(|global| global.active_workers()),
            q_stats: self.q_cache.get_bucket_stats(bucket),
            mrf_stats: self.mrf_stats.snapshot(),
            ..Default::default()
        };
        let cache = self.rw_mutex.read();
        let Some(bucket_stats) = cache.get(bucket) else { return stats };
        // calculate large, small transfers and total transfer rates per replication target at bucket level
        let mut total_peak = 0f64;
        stats.tgt_xfer_stats = bucket_stats.stats.iter().map(|(arn, stat)| (arn.clone(), target_transfer_stats(stat, &mut total_peak))).collect();
        // calculate large, small and total transfer rates for a s3.lite node
        let mut node = NodeTransferRates::default();
        for target in stats.tgt_xfer_stats.values() {
            node.add(target);
        }
        stats.xfer_stats = node.into_stats();
        stats
    }

    /// populate queue totals for node and active workers in use for metrics
    pub fn get_node_queue_stats_summary(&self) -> ReplQNodeStats {
        let mut qs = ReplQNodeStats::default();
        qs.node_name = self.host.node.local_node_name();
        qs.uptime = utc_now().timestamp() - chrono::DateTime::<chrono::Utc>::from(*self.app.life.boot_time).timestamp();
        qs.active_workers = concrete_replication_stats(&self.app.repl).active_workers();
        qs.xfer_stats = HashMap::new();
        qs.q_stats = self.q_cache.get_site_stats();
        qs.mrf_stats = self.mrf_stats.snapshot();
        let cache = self.rw_mutex.read();
        let sender = new_xfer_stats();
        for (_, brs) in cache.iter() {
            for (_, stat) in brs.stats.iter() {
                // NOTE: Go shadows `tx` here, so the outer tx is never updated
                let sender = sender.merge(&stat.xfer_rate_lrg);
                let _tx = sender.merge(&stat.xfer_rate_sml);
            }
        }
        qs.xfer_stats.insert(TOTAL.to_string(), sender);
        qs
    }
}
