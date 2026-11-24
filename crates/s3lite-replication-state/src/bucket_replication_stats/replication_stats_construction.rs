use crate::*;
use crate::prelude::*;
use parking_lot::RwLock as RWMutex;
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use s3lite_rt::supervisor::spawn_supervised;
use crate::bucket_replication_stats::replication_mrf_counters::ReplicationMRFCounters;
use crate::bucket_replication_stats::replication_stats::ReplicationStats;

// NewReplicationStats initialize in-memory replication statistics
pub fn new_replication_stats(app: &'static AppState, ctx: &Ctx, _object_api: Arc<dyn ObjectLayer>) -> Arc<ReplicationStats> {
    let rs = ReplicationStats {
        app,
        host: app.host_ports(),
        cache: (),
        most_recent_stats: (),
        rw_mutex: RWMutex::new(HashMap::new()),
        most_recent_stats_mu: Mutex::new(BucketStatsMap::default()),
        wlock: RWMutex::new(()),
        q_cache: new_queue_cache(),
        p_cache: new_proxy_stats_cache(),
        sr_stats: Arc::new(new_sr_stats()),
        mrf_stats: ReplicationMRFCounters::default(),
        moving_avg_ticker: tokio::sync::Mutex::new(tokio::time::interval(Duration::from_secs(2))),
        w_timer: tokio::sync::Mutex::new(tokio::time::interval(Duration::from_secs(2))),
        q_timer: tokio::sync::Mutex::new(tokio::time::interval(Duration::from_secs(2))),

        workers: Mutex::new(ActiveWorkerStat::default()),
    };
    let rs = Arc::new(rs);
    let (r1, c1) = (rs.clone(), ctx.clone());
    spawn_supervised("replication worker metrics", ctx.to_token(), move || {
        let (rs, ctx) = (r1.clone(), c1.clone());
        async move { rs.collect_worker_metrics(&ctx).await }
    });
    let (r2, c2) = (rs.clone(), ctx.clone());
    spawn_supervised("replication queue metrics", ctx.to_token(), move || {
        let (rs, ctx) = (r2.clone(), c2.clone());
        async move { rs.collect_queue_metrics(&ctx).await }
    });
    rs
}

/// The transfer rates of one replication target: large and small objects, and both together.
/// `total_peak` is the highest rate seen so far over the targets of the bucket.
pub(super) fn target_transfer_stats(stat: &BucketReplicationStat, total_peak: &mut f64) -> HashMap<RMetricName, XferStats> {
    let (large, small) = (&stat.xfer_rate_lrg, &stat.xfer_rate_sml);
    let (large_curr, small_curr) = (large.curr(), small.curr());
    *total_peak = total_peak.max(large.peak).max(small.peak).max(large_curr).max(small_curr);
    let active = [large.peak, small.peak].iter().filter(|peak| **peak > 0.0).count();
    let mut rates = HashMap::from([
        (LARGE.to_string(), XferStats { avg: large.avg, curr: large_curr, peak: f64::max(large.peak, large_curr), ..Default::default() }),
        (SMALL.to_string(), XferStats { avg: small.avg, curr: small_curr, peak: f64::max(small.peak, small_curr), ..Default::default() }),
    ]);
    if active > 0 {
        rates.insert(TOTAL.to_string(), XferStats { avg: (large.avg + small.avg) / active as f64, curr: (small_curr + large_curr) / active as f64, peak: *total_peak, ..Default::default() });
    }
    rates
}

#[cfg(test)]
mod tests;
