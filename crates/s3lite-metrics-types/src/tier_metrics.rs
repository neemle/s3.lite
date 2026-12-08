//! The statistics of the requests served by the warm tiers: the values the process state holds and the descriptions of their metrics.
use crate::cmd::{COUNTER_METRIC, GAUGE_METRIC, MetricDescription, MetricV2, NODE_METRIC_NAMESPACE, TIER_REQUESTS_FAILURE, TIER_REQUESTS_SUCCESS, TIER_SUBSYSTEM, TTLB_DISTRIBUTION, get_histogram_metrics};
use parking_lot::RwLock as PLRwLock;
use s3lite_promkit as prom;
use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Duration;

// struct { success, failure int64 }
#[derive(Debug, Clone, Copy, Default)]
pub struct TierRequestsStat {
    pub success: i64,
    pub failure: i64,
}

pub struct TierMetrics {
    pub rw_mutex: PLRwLock<()>, // protects requestsCount only
    pub requests_count: PLRwLock<HashMap<String, TierRequestsStat>>,
    pub histogram: prom::HistogramVec,
}

// {srv_node}_{tier}_{ttlb_seconds_distribution}
pub static TIER_TTLBMD: LazyLock<MetricDescription> = LazyLock::new(|| MetricDescription {
    namespace: NODE_METRIC_NAMESPACE.get().into(),
    subsystem: TIER_SUBSYSTEM,
    name: TTLB_DISTRIBUTION,
    help: "Distribution of time to last byte for objects downloaded from warm tier".to_string(),
    type_: GAUGE_METRIC,
});

// {srv_node}_{tier}_{requests_success}
pub static TIER_REQUESTS_SUCCESS_MD: LazyLock<MetricDescription> = LazyLock::new(|| MetricDescription {
    namespace: NODE_METRIC_NAMESPACE.get().into(),
    subsystem: TIER_SUBSYSTEM,
    name: TIER_REQUESTS_SUCCESS,
    help: "Number of requests to download object from warm tier that were successful".to_string(),
    type_: COUNTER_METRIC,
});

// {srv_node}_{tier}_{requests_failure}
pub static TIER_REQUESTS_FAILURE_MD: LazyLock<MetricDescription> = LazyLock::new(|| MetricDescription {
    namespace: NODE_METRIC_NAMESPACE.get().into(),
    subsystem: TIER_SUBSYSTEM,
    name: TIER_REQUESTS_FAILURE,
    help: "Number of requests to download object from warm tier that failed".to_string(),
    type_: COUNTER_METRIC,
});

impl TierMetrics {
    pub fn observe(&self, tier: &str, dur: Duration) {
        self.histogram
            .with_label_values(&[tier])
            .observe(dur.as_secs_f64());
    }

    pub fn log_success(&self, tier: &str) {
        let _g = self.rw_mutex.write();

        let mut rc = self.requests_count.write();
        let mut stat = rc.get(tier).copied().unwrap_or_default();
        stat.success += 1;
        rc.insert(tier.to_string(), stat);
    }

    pub fn log_failure(&self, tier: &str) {
        let _g = self.rw_mutex.write();

        let mut rc = self.requests_count.write();
        let mut stat = rc.get(tier).copied().unwrap_or_default();
        stat.failure += 1;
        rc.insert(tier.to_string(), stat);
    }
}

impl TierMetrics {
    pub async fn report(&self) -> Vec<MetricV2> {
        let mut metrics = get_histogram_metrics(&self.histogram, TIER_TTLBMD.clone(), true, true);
        let _g = self.rw_mutex.read();
        for (tier, stat) in self.requests_count.read().iter() {
            metrics.push(MetricV2 {
                description: TIER_REQUESTS_SUCCESS_MD.clone(),
                value: stat.success as f64,
                variable_labels: HashMap::from([("tier".to_string(), tier.clone())]),
                ..Default::default()
            });
            metrics.push(MetricV2 {
                description: TIER_REQUESTS_FAILURE_MD.clone(),
                value: stat.failure as f64,
                variable_labels: HashMap::from([("tier".to_string(), tier.clone())]),
                ..Default::default()
            });
        }
        metrics
    }
}
