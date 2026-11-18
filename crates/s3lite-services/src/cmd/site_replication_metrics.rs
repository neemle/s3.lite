//! PORT OF go-src/cmd/site-replication-metrics.go (288 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use s3lite_rt::supervisor::spawn_supervised;

use std::sync::atomic::AtomicI64;
use parking_lot::RwLock as PLRwLock;
use crate::admin_types;

pub use s3lite_types::reloc::replication::{RStat, RTimedMetrics};

// Copyright (c) 2015-2022 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

//go:generate msgp -file $GOFILE

// SRStats has replication stats at site level
// NOTE(port): not serde-derived (holds Arc<lock>); the shared fields are Arcs so a handle can be
// cloned into the trackEWMA task (Go: `go s.trackEWMA()` on the escaping &s).
#[derive(Clone)]
pub struct SRStats {
    // Total Replica size in bytes
    pub replica_size: Arc<AtomicI64>,
    // Total Replica received
    pub replica_count: Arc<AtomicI64>,
    pub m: Arc<PLRwLock<HashMap<String, SRStatus>>>, // json:"srStatusMap"

    pub moving_avg_ticker: Duration, // Ticker for calculating moving averages (time.NewTicker(2s))
    pub lock: Arc<PLRwLock<()>>,   // mutex for srStats
}

// SRStatus has replication stats at deployment level
#[derive(Default, Serialize, Deserialize)]
pub struct SRStatus {
    #[serde(rename = "completedReplicationSize")]
    pub replicated_size: i64,
    // Total number of failed operations including metadata updates in the last minute
    #[serde(rename = "failedReplication")]
    pub failed: RTimedMetrics,
    // Total number of completed operations
    #[serde(rename = "replicationCount")]
    pub replicated_count: i64,
    // Replication latency information
    #[serde(rename = "replicationLatency")]
    pub latency: ReplicationLatency,
    // transfer rate for large uploads
    #[serde(rename = "largeTransferRate", alias = "lt")]
    pub xfer_rate_lrg: Option<XferStats>,
    // transfer rate for small uploads
    #[serde(rename = "smallTransferRate", alias = "st")]
    pub xfer_rate_sml: Option<XferStats>,
    // Endpoint is the replication target endpoint
    #[serde(skip)]
    pub endpoint: String,
    // Secure is true if the replication target endpoint is secure
    #[serde(skip)]
    pub secure: bool,
}

impl SRStats {
    pub(crate) fn update(&self, state: &ReplStat, d_id: &str) {
        let sr = self;
        let _l = sr.lock.write(); // defer sr.lock.Unlock()
        let mut m = sr.m.write();
        if !m.contains_key(d_id) {
            m.insert(d_id.to_string(), SRStatus {
                xfer_rate_lrg: Some(new_xfer_stats()),
                xfer_rate_sml: Some(new_xfer_stats()),
                ..Default::default()
            });
        }
        let srs = m.get_mut(d_id).unwrap();
        srs.endpoint = state.endpoint.clone();
        srs.secure = state.secure;
        if state.completed {
            srs.replicated_size += state.transfer_size;
            srs.replicated_count += 1;
            if state.transfer_duration > Duration::ZERO {
                srs.latency.update(state.transfer_size, state.transfer_duration);
                srs.update_xfer_rate(state.transfer_size, state.transfer_duration);
            }
        } else if state.failed {
            srs.failed.addsize(state.transfer_size, state.err.as_ref());
        } else if state.pending {
        }
    }

    pub fn get(&self, replication: &ReplState) -> HashMap<String, SRMetric> {
        let sr = self;
        let ep_map = replication.bucket_target_sys.read().clone().unwrap().health_stats();

        let _l = sr.lock.read(); // defer sr.lock.RUnlock()
        let sr_m = sr.m.read();
        let mut m: HashMap<String, SRMetric> = HashMap::with_capacity(sr_m.len());
        for (d_id, v) in sr_m.iter() {
            let mut t = new_xfer_stats();
            let mut mx: HashMap<RMetricName, XferStats> = HashMap::new();

            if let Some(lrg) = &v.xfer_rate_lrg {
                mx.insert(LARGE.to_string(), lrg.duplicate());
                let mm = t.merge(lrg);
                t = mm;
            }
            if let Some(sml) = &v.xfer_rate_sml {
                mx.insert(SMALL.to_string(), sml.duplicate());
                let mm = t.merge(sml);
                t = mm;
            }

            mx.insert(TOTAL.to_string(), t);
            let mut metric = SRMetric {
                replicated_size: v.replicated_size,
                replicated_count: v.replicated_count,
                deployment_id: d_id.clone(),
                failed: v.failed.to_metric(),
                xfer_stats: mx,
                ..Default::default()
            };
            if let Some(ep_health) = ep_map.get(&v.endpoint) {
                metric.endpoint = ep_health.endpoint.clone();
                metric.total_downtime = ep_health.offline_duration;
                metric.last_online = ep_health.last_online;
                metric.online = ep_health.online;
                metric.latency = admin_types::LatencyStat {
                    curr: ep_health.latency.curr,
                    avg: ep_health.latency.avg,
                    max: ep_health.latency.peak,
                };
            }
            m.insert(d_id.clone(), metric);
        }
        m
    }
}

impl SRStatus {
    pub fn update_xfer_rate(&mut self, size: i64, duration: Duration) {
        let srs = self;
        if size > MIN_LARGE_OBJ_SIZE {
            srs.xfer_rate_lrg.as_mut().unwrap().add_size(size, duration);
        } else {
            srs.xfer_rate_sml.as_mut().unwrap().add_size(size, duration);
        }
    }
}

pub fn new_sr_stats() -> SRStats {
    let s = SRStats {
        replica_size: Arc::new(AtomicI64::new(0)),
        replica_count: Arc::new(AtomicI64::new(0)),
        m: Arc::new(PLRwLock::new(HashMap::new())),
        moving_avg_ticker: Duration::from_secs(2),
        lock: Arc::new(PLRwLock::new(())),
    };
    let t = s.clone();
    spawn_supervised("site replication stats EWMA", GLOBAL_CONTEXT.to_token(), move || {
        let t = t.clone();
        async move { t.track_ewma().await }
    });
    s
}

impl SRStats {
    pub async fn track_ewma(&self) {
        let sr = self;
        let mut ticker = tokio::time::interval(sr.moving_avg_ticker);
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    sr.update_moving_avg();
                }
                _ = GLOBAL_CONTEXT.cancelled() => {
                    return;
                }
            }
        }
    }

    pub fn update_moving_avg(&self) {
        let sr = self;
        let _l = sr.lock.write(); // defer sr.lock.Unlock()
        for s in sr.m.read().values() {
            s.xfer_rate_lrg.as_ref().unwrap().measure.as_ref().unwrap().update_exponential_moving_average(Timestamp::now());
            s.xfer_rate_sml.as_ref().unwrap().measure.as_ref().unwrap().update_exponential_moving_average(Timestamp::now());
        }
    }
}

// SRMetric captures replication metrics for a deployment
#[derive(Default, Serialize, Deserialize)]
pub struct SRMetric {
    #[serde(rename = "deploymentID")]
    pub deployment_id: String,
    #[serde(rename = "endpoint")]
    pub endpoint: String,
    #[serde(rename = "totalDowntime")]
    pub total_downtime: Duration,
    #[serde(rename = "lastOnline")]
    pub last_online: Timestamp,
    #[serde(rename = "isOnline")]
    pub online: bool,
    #[serde(rename = "latency")]
    pub latency: admin_types::LatencyStat,

    // replication metrics across buckets roll up
    #[serde(rename = "replicatedSize")]
    pub replicated_size: i64,
    // Total number of completed operations
    #[serde(rename = "replicatedCount")]
    pub replicated_count: i64,
    // Failed captures replication errors in various time windows

    #[serde(rename = "failed")]
    pub failed: admin_types::TimedErrStats,

    #[serde(rename = "transferSummary")]
    pub xfer_stats: HashMap<RMetricName, XferStats>,
}

// SRMetricsSummary captures summary of replication counts across buckets on site
// along with op metrics rollup.
#[derive(Default, Serialize, Deserialize)]
pub struct SRMetricsSummary {
    // op metrics roll up
    #[serde(rename = "activeWorkers")]
    pub active_workers: ActiveWorkerStat,

    // Total Replica size in bytes
    #[serde(rename = "replicaSize")]
    pub replica_size: i64,

    // Total number of replica received
    #[serde(rename = "replicaCount")]
    pub replica_count: i64,
    // Queued operations
    #[serde(rename = "queued")]
    pub queued: InQueueMetric,
    // Proxy stats
    #[serde(rename = "proxied")]
    pub proxied: ProxyMetric,
    // replication metrics summary for each site replication peer
    #[serde(rename = "replMetrics")]
    pub metrics: HashMap<String, SRMetric>,
    // uptime of node being queried for site replication metrics
    #[serde(rename = "uptime")]
    pub uptime: i64,
}
