//! PORT OF go-src/cmd/site-replication-metrics.go (288 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::util::supervisor::spawn_supervised;

use std::sync::atomic::{AtomicI64, Ordering};
use chrono::{DateTime, Utc};
use parking_lot::RwLock as PLRwLock;
use crate::minio_go as minio;
use crate::madmin;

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

// RStat has replication error stats
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RStat {
    #[serde(rename = "count")]
    pub Count: i64,
    #[serde(rename = "bytes")]
    pub Bytes: i64,
}

// RTimedMetrics has replication error stats for various time windows
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct RTimedMetrics {
    #[serde(rename = "lastHour")]
    pub LastHour: ReplicationLastHour,
    #[serde(rename = "sinceUptime")]
    pub SinceUptime: RStat,
    pub LastMinute: ReplicationLastMinute,
    // Error counts
    #[serde(rename = "errCounts")]
    pub ErrCounts: HashMap<String, i32>, // Count of credential errors
}

impl RTimedMetrics {
    pub fn String(&self) -> String {
        let rt = self;
        let s = rt.toMetric();
        format!("Errors in LastMinute: {}, LastHour: {}, SinceUptime: {}", s.LastMinute.Count, s.LastHour.Count, s.Totals.Count)
    }

    pub fn toMetric(&self) -> madmin::TimedErrStats {
        let rt = self;
        // (rt == nil is not representable)
        let mut errCounts: HashMap<String, i32> = HashMap::new();
        errCounts.extend(rt.ErrCounts.iter().map(|(k, v)| (k.clone(), *v)));
        let minuteTotals = rt.LastMinute.getTotal();
        let hourTotals = rt.LastHour.getTotal();
        madmin::TimedErrStats {
            LastMinute: madmin::RStat {
                Count: minuteTotals.N as f64,
                Bytes: minuteTotals.Size,
            },
            LastHour: madmin::RStat {
                Count: hourTotals.N as f64,
                Bytes: hourTotals.Size,
            },
            Totals: madmin::RStat {
                Count: rt.SinceUptime.Count as f64,
                Bytes: rt.SinceUptime.Bytes,
            },
            ErrCounts: errCounts,
        }
    }

    pub fn addsize(&mut self, size: i64, err: Option<&Error>) {
        let rt = self;
        // failures seen since uptime
        rt.SinceUptime.Bytes += size; // atomic.AddInt64
        rt.SinceUptime.Count += 1; // atomic.AddInt64
        rt.LastMinute.addsize(size);
        rt.LastHour.addsize(size);
        if let Some(err) = err {
            if minio::ToErrorResponse(err).Code == "AccessDenied" {
                *rt.ErrCounts.entry("AccessDenied".to_string()).or_insert(0) += 1;
            }
        }
    }

    pub fn merge(&self, o: &RTimedMetrics) -> RTimedMetrics {
        let rt = self;
        let mut n = RTimedMetrics::default();
        n.SinceUptime.Bytes = rt.SinceUptime.Bytes + o.SinceUptime.Bytes;
        n.SinceUptime.Count = rt.SinceUptime.Count + o.SinceUptime.Count;

        n.LastMinute = n.LastMinute.merge(&rt.LastMinute);
        n.LastMinute = n.LastMinute.merge(&o.LastMinute);
        n.LastHour = n.LastHour.merge(&rt.LastHour);
        n.LastHour = n.LastHour.merge(&o.LastHour);
        n.ErrCounts = HashMap::new();
        n.ErrCounts.extend(rt.ErrCounts.iter().map(|(k, v)| (k.clone(), *v)));
        for (k, v) in o.ErrCounts.iter() {
            *n.ErrCounts.entry(k.clone()).or_insert(0) += *v;
        }
        n
    }
}

// SRStats has replication stats at site level
// NOTE(port): not serde-derived (holds Arc<lock>); the shared fields are Arcs so a handle can be
// cloned into the trackEWMA task (Go: `go s.trackEWMA()` on the escaping &s).
#[derive(Clone)]
pub struct SRStats {
    // Total Replica size in bytes
    pub ReplicaSize: Arc<AtomicI64>,
    // Total Replica received
    pub ReplicaCount: Arc<AtomicI64>,
    pub M: Arc<PLRwLock<HashMap<String, SRStatus>>>, // json:"srStatusMap"

    pub movingAvgTicker: Duration, // Ticker for calculating moving averages (time.NewTicker(2s))
    pub lock: Arc<PLRwLock<()>>,   // mutex for srStats
}

// SRStatus has replication stats at deployment level
#[derive(Default, Serialize, Deserialize)]
pub struct SRStatus {
    #[serde(rename = "completedReplicationSize")]
    pub ReplicatedSize: i64,
    // Total number of failed operations including metadata updates in the last minute
    #[serde(rename = "failedReplication")]
    pub Failed: RTimedMetrics,
    // Total number of completed operations
    #[serde(rename = "replicationCount")]
    pub ReplicatedCount: i64,
    // Replication latency information
    #[serde(rename = "replicationLatency")]
    pub Latency: ReplicationLatency,
    // transfer rate for large uploads
    #[serde(rename = "largeTransferRate", alias = "lt")]
    pub XferRateLrg: Option<XferStats>,
    // transfer rate for small uploads
    #[serde(rename = "smallTransferRate", alias = "st")]
    pub XferRateSml: Option<XferStats>,
    // Endpoint is the replication target endpoint
    #[serde(skip)]
    pub Endpoint: String,
    // Secure is true if the replication target endpoint is secure
    #[serde(skip)]
    pub Secure: bool,
}

impl SRStats {
    pub fn update(&self, st: &replStat, dID: &str) {
        let sr = self;
        let _l = sr.lock.write(); // defer sr.lock.Unlock()
        let mut m = sr.M.write();
        if !m.contains_key(dID) {
            m.insert(dID.to_string(), SRStatus {
                XferRateLrg: Some(newXferStats()),
                XferRateSml: Some(newXferStats()),
                ..Default::default()
            });
        }
        let srs = m.get_mut(dID).unwrap();
        srs.Endpoint = st.Endpoint.clone();
        srs.Secure = st.Secure;
        if st.Completed {
            srs.ReplicatedSize += st.TransferSize;
            srs.ReplicatedCount += 1;
            if st.TransferDuration > Duration::ZERO {
                srs.Latency.update(st.TransferSize, st.TransferDuration);
                srs.updateXferRate(st.TransferSize, st.TransferDuration);
            }
        } else if st.Failed {
            srs.Failed.addsize(st.TransferSize, st.Err.as_ref());
        } else if st.Pending {
        }
    }

    pub fn get(&self) -> HashMap<String, SRMetric> {
        let sr = self;
        let epMap = globalBucketTargetSys.read().clone().unwrap().healthStats();

        let _l = sr.lock.read(); // defer sr.lock.RUnlock()
        let srM = sr.M.read();
        let mut m: HashMap<String, SRMetric> = HashMap::with_capacity(srM.len());
        for (dID, v) in srM.iter() {
            let mut t = newXferStats();
            let mut mx: HashMap<RMetricName, XferStats> = HashMap::new();

            if let Some(lrg) = &v.XferRateLrg {
                mx.insert(Large.to_string(), lrg.Clone());
                let mm = t.merge(lrg);
                t = mm;
            }
            if let Some(sml) = &v.XferRateSml {
                mx.insert(Small.to_string(), sml.Clone());
                let mm = t.merge(sml);
                t = mm;
            }

            mx.insert(Total.to_string(), t);
            let mut metric = SRMetric {
                ReplicatedSize: v.ReplicatedSize,
                ReplicatedCount: v.ReplicatedCount,
                DeploymentID: dID.clone(),
                Failed: v.Failed.toMetric(),
                XferStats: mx,
                ..Default::default()
            };
            if let Some(epHealth) = epMap.get(&v.Endpoint) {
                metric.Endpoint = epHealth.Endpoint.clone();
                metric.TotalDowntime = epHealth.offlineDuration;
                metric.LastOnline = epHealth.lastOnline;
                metric.Online = epHealth.Online;
                metric.Latency = madmin::LatencyStat {
                    Curr: epHealth.latency.curr,
                    Avg: epHealth.latency.avg,
                    Max: epHealth.latency.peak,
                };
            }
            m.insert(dID.clone(), metric);
        }
        m
    }
}

impl SRStatus {
    pub fn updateXferRate(&mut self, sz: i64, duration: Duration) {
        let srs = self;
        if sz > minLargeObjSize {
            srs.XferRateLrg.as_mut().unwrap().addSize(sz, duration);
        } else {
            srs.XferRateSml.as_mut().unwrap().addSize(sz, duration);
        }
    }
}

pub fn newSRStats() -> SRStats {
    let s = SRStats {
        ReplicaSize: Arc::new(AtomicI64::new(0)),
        ReplicaCount: Arc::new(AtomicI64::new(0)),
        M: Arc::new(PLRwLock::new(HashMap::new())),
        movingAvgTicker: Duration::from_secs(2),
        lock: Arc::new(PLRwLock::new(())),
    };
    let t = s.clone();
    spawn_supervised("site replication stats EWMA", GlobalContext.token.clone(), move || {
        let t = t.clone();
        async move { t.trackEWMA().await }
    });
    s
}

impl SRStats {
    pub async fn trackEWMA(&self) {
        let sr = self;
        let mut ticker = tokio::time::interval(sr.movingAvgTicker);
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    sr.updateMovingAvg();
                }
                _ = GlobalContext.Done() => {
                    return;
                }
            }
        }
    }

    pub fn updateMovingAvg(&self) {
        let sr = self;
        let _l = sr.lock.write(); // defer sr.lock.Unlock()
        for (_, s) in sr.M.read().iter() {
            s.XferRateLrg.as_ref().unwrap().measure.as_ref().unwrap().updateExponentialMovingAverage(crate::domain::kernel::gotime::Now());
            s.XferRateSml.as_ref().unwrap().measure.as_ref().unwrap().updateExponentialMovingAverage(crate::domain::kernel::gotime::Now());
        }
    }
}

// SRMetric captures replication metrics for a deployment
#[derive(Default, Serialize, Deserialize)]
pub struct SRMetric {
    #[serde(rename = "deploymentID")]
    pub DeploymentID: String,
    #[serde(rename = "endpoint")]
    pub Endpoint: String,
    #[serde(rename = "totalDowntime")]
    pub TotalDowntime: Duration,
    #[serde(rename = "lastOnline")]
    pub LastOnline: crate::domain::kernel::gotime::Time,
    #[serde(rename = "isOnline")]
    pub Online: bool,
    #[serde(rename = "latency")]
    pub Latency: madmin::LatencyStat,

    // replication metrics across buckets roll up
    #[serde(rename = "replicatedSize")]
    pub ReplicatedSize: i64,
    // Total number of completed operations
    #[serde(rename = "replicatedCount")]
    pub ReplicatedCount: i64,
    // Failed captures replication errors in various time windows

    #[serde(rename = "failed")]
    pub Failed: madmin::TimedErrStats,

    #[serde(rename = "transferSummary")]
    pub XferStats: HashMap<RMetricName, XferStats>,
}

// SRMetricsSummary captures summary of replication counts across buckets on site
// along with op metrics rollup.
#[derive(Default, Serialize, Deserialize)]
pub struct SRMetricsSummary {
    // op metrics roll up
    #[serde(rename = "activeWorkers")]
    pub ActiveWorkers: ActiveWorkerStat,

    // Total Replica size in bytes
    #[serde(rename = "replicaSize")]
    pub ReplicaSize: i64,

    // Total number of replica received
    #[serde(rename = "replicaCount")]
    pub ReplicaCount: i64,
    // Queued operations
    #[serde(rename = "queued")]
    pub Queued: InQueueMetric,
    // Proxy stats
    #[serde(rename = "proxied")]
    pub Proxied: ProxyMetric,
    // replication metrics summary for each site replication peer
    #[serde(rename = "replMetrics")]
    pub Metrics: HashMap<String, SRMetric>,
    // uptime of node being queried for site replication metrics
    #[serde(rename = "uptime")]
    pub Uptime: i64,
}
