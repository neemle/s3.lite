use crate::*;
use crate::prelude::*;
use parking_lot::RwLock as RWMutex;
use s3lite_time::Timestamp;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use std::sync::atomic::Ordering;
use s3lite_ctx::Ctx;
use crate::internal::bucket::replication;
use crate::bucket_replication_stats::replication_mrf_counters::ReplicationMRFCounters;

// ReplicationStats holds the global in-memory replication stats
// NOTE: Go's *ReplicationStats may be nil (every method begins with `if r == nil`); receivers are &self here
// and the nil checks are kept as comments.
// TODO(port): Go embeds sync.RWMutex (guards Cache) and has a separate mostRecentStatsMu/wlock; here the
// guarded data lives inside the lock: RWMutex -> Cache, mostRecentStatsMu -> mostRecentStats, wlock -> workers.
pub struct ReplicationStats {
    /// The process state the stats read: the node name, the boot time, the peers, the replication pool.
    pub app: &'static AppState,
    pub host: HostPorts<'static>,
    // map of site deployment ID to site replication status
    // for site replication - maintain stats at global level
    pub sr_stats: Arc<SRStats>,
    // active worker stats
    pub workers: Mutex<ActiveWorkerStat>,
    // queue stats cache
    pub q_cache: QueueCache,

    pub p_cache: ProxyStatsCache,
    // mrf backlog stats
    pub mrf_stats: ReplicationMRFCounters,
    // for bucket replication, continue to use existing cache
    pub cache: (), // see RWMutex
    pub most_recent_stats: (), // see mostRecentStatsMu
    pub rw_mutex: RWMutex<HashMap<String, BucketReplicationStats>>, // mutex for Cache
    pub most_recent_stats_mu: Mutex<BucketStatsMap>, // mutex for mostRecentStats

    pub wlock: RWMutex<()>, // mutex for active workers

    pub moving_avg_ticker: tokio::sync::Mutex<tokio::time::Interval>, // Ticker for calculating moving averages
    pub w_timer: tokio::sync::Mutex<tokio::time::Interval>, // ticker for calculating active workers
    pub q_timer: tokio::sync::Mutex<tokio::time::Interval>, // ticker for calculating queue stats
}

impl ReplicationStats {
    pub async fn track_ewma(&self) {
        loop {
            let mut ticker = self.moving_avg_ticker.lock().await;
            tokio::select! {
                _ = ticker.tick() => {
                    self.update_moving_avg();
                }
                _ = GLOBAL_CONTEXT.cancelled() => {
                    return;
                }
            }
        }
    }

    pub fn update_moving_avg(&self) {
        let cache = self.rw_mutex.read();
        for (_, stats) in cache.iter() {
            for (_, state) in stats.stats.iter() {
                state.xfer_rate_lrg.measure.as_ref().unwrap().update_exponential_moving_average(Timestamp::now());
                state.xfer_rate_sml.measure.as_ref().unwrap().update_exponential_moving_average(Timestamp::now());
            }
        }
        drop(cache);
    }

    // ActiveWorkers returns worker stats
    pub fn active_workers(&self) -> ActiveWorkerStat {
        // if r == nil { return ActiveWorkerStat{} }
        let _g = self.wlock.read();
        let w = self.workers.lock().get();
        ActiveWorkerStat {
            curr: w.curr,
            max: w.max,
            avg: w.avg,
            ..Default::default()
        }
    }

    pub async fn collect_worker_metrics(&self, ctx: &Ctx) {
        // if r == nil { return }
        loop {
            let mut timer = self.w_timer.lock().await;
            tokio::select! {
                _ = ctx.cancelled() => {
                    return;
                }
                _ = timer.tick() => {
                    let _g = self.wlock.write();
                    self.workers.lock().update(&self.app.repl);
                }
            }
        }
    }

    pub async fn collect_queue_metrics(&self, ctx: &Ctx) {
        // if r == nil { return }

        loop {
            let mut timer = self.q_timer.lock().await;
            tokio::select! {
                _ = ctx.cancelled() => {
                    return;
                }
                _ = timer.tick() => {
                    self.q_cache.update();
                }
            }
        }
    }

    // Delete deletes in-memory replication statistics for a bucket.
    pub fn delete(&self, bucket: &str) {
        // if r == nil { return }

        let mut cache = self.rw_mutex.write();
        cache.remove(bucket);
    }

    // UpdateReplicaStat updates in-memory replica statistics with new values.
    pub fn update_replica_stat(&self, bucket: &str, n: i64) {
        // if r == nil { return }

        let mut cache = self.rw_mutex.write();
        let bs = cache.entry(bucket.to_string()).or_insert_with(|| *new_bucket_replication_stats());
        bs.replica_size += n;
        bs.replica_count += 1;
        self.sr_update_replica_stat(n);
    }

    pub fn sr_update_replica_stat(&self, size: i64) {
        // if r == nil { return }
        self.sr_stats.replica_size.fetch_add(size, Ordering::SeqCst);
        self.sr_stats.replica_count.fetch_add(1, Ordering::SeqCst);
    }

    pub async fn sr_update(&self, sr: ReplStat) {
        self.update_site_stat(&**self.app.repl.site_replication_sys, &sr);
    }

    pub(super) fn update_site_stat(&self, site: &dyn SiteReplicationState, sr: &ReplStat) {
        if let Ok(d_id) = site.get_depl_id_for_endpoint(&sr.endpoint()) {
            self.sr_stats.update(sr, &d_id);
        }
    }

    // Update updates in-memory replication statistics with new values.
    pub async fn update(&self, bucket: &str, target: &ReplicatedTargetInfo, status: replication::StatusType, prev_status: replication::StatusType) {
        // if r == nil { return }
        let stat = ReplStat::of_change(target, status, prev_status);

        // update site-replication in-memory stats
        if stat.completed || stat.failed {
            self.sr_update(stat.clone()).await;
        }

        let mut cache = self.rw_mutex.write();

        // update bucket replication in-memory stats
        let bucket_stats = cache.entry(bucket.to_string()).or_insert_with(|| *new_bucket_replication_stats());
        let target_stat = bucket_stats.stats.entry(target.arn.clone()).or_insert_with(|| BucketReplicationStat {
            xfer_rate_lrg: Box::new(new_xfer_stats()),
            xfer_rate_sml: Box::new(new_xfer_stats()),
            ..Default::default()
        });

        if stat.completed {
            target_stat.replicated_size += stat.transfer_size;
            target_stat.replicated_count += 1;
            if stat.transfer_duration > Duration::ZERO {
                target_stat.latency.update(stat.transfer_size, stat.transfer_duration);
                target_stat.update_xfer_rate(stat.transfer_size, stat.transfer_duration);
            }
        } else if stat.failed {
            target_stat.fail_stats.addsize(stat.transfer_size, stat.err.as_ref());
        }
    }
}

impl ReplicationStats {
    // GetAll returns replication metrics for all buckets at once.
    pub fn get_all(&self) -> HashMap<String, BucketReplicationStats> {
        // if r == nil { return map[string]BucketReplicationStats{} }

        let cache = self.rw_mutex.read();

        let mut bucket_replication_stats: HashMap<String, BucketReplicationStats> = HashMap::with_capacity(cache.len());
        for (k, stat) in cache.iter() {
            bucket_replication_stats.insert(k.clone(), stat.duplicate());
        }
        drop(cache);
        let keys: Vec<String> = bucket_replication_stats.keys().cloned().collect();
        for k in keys {
            let mut stat = bucket_replication_stats.get(&k).cloned().unwrap();
            stat.q_stat = self.q_cache.get_bucket_stats(&k);
            bucket_replication_stats.insert(k, stat);
        }

        bucket_replication_stats
    }

    pub fn get_sr_metrics_for_node(&self) -> SRMetricsSummary {
        // if r == nil { return SRMetricsSummary{} }

        
        SRMetricsSummary {
            uptime: utc_now().timestamp() - DateTime::<Utc>::from(*self.app.life.boot_time).timestamp(),
            queued: self.q_cache.get_site_stats(),
            active_workers: self.active_workers(),
            metrics: self.sr_stats.get(&self.app.repl),
            proxied: self.p_cache.get_site_stats(),
            replica_size: self.sr_stats.replica_size.load(Ordering::SeqCst),
            replica_count: self.sr_stats.replica_count.load(Ordering::SeqCst),
            ..Default::default()
        }
    }

    // Get replication metrics for a bucket from this node since this node came up.
    pub fn get_value(&self, bucket: &str) -> BucketReplicationStats {
        // if r == nil { return BucketReplicationStats{Stats: make(map[string]*BucketReplicationStat)} }

        let cache = self.rw_mutex.read();

        match cache.get(bucket) {
            None => BucketReplicationStats { stats: HashMap::new(), ..Default::default() },
            Some(state) => state.duplicate(),
        }
    }
}
