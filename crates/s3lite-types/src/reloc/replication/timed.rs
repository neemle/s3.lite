//! Timed replication counters (last minute / last hour / since uptime) shared by the bucket and site replication stats.
#![warn(unused_must_use)]
use super::*;
use crate::domain::types::last_minute::*;

/// ReplicationLastMinute has last minute replication counters
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ReplicationLastMinute {
    #[serde(rename = "LastMinute")]
    pub last_minute: LastMinuteLatency,
}

impl ReplicationLastMinute {
    pub fn merge(&self, other: &ReplicationLastMinute) -> ReplicationLastMinute {
        
        ReplicationLastMinute { last_minute: self.last_minute.merge(other.last_minute) }
    }

    pub fn addsize(&mut self, n: i64) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        self.last_minute.add_all(now - 1, AccElem { total: now - 1, size: n, n: 1 });
    }

    pub fn string(&self) -> String {
        let total = self.get_total();
        format!("ReplicationLastMinute sz= {}, n={} , dur={}", total.size, total.n, total.total)
    }

    pub fn get_total(&self) -> AccElem {
        let mut lm = self.last_minute; // lastMinuteLatency is Copy; getTotal forwards the window
        lm.get_total()
    }
}

/// ReplicationLastHour keeps track of replication counts over the last hour
#[derive(Clone, Serialize, Deserialize)]
pub struct ReplicationLastHour {
    #[serde(rename = "Totals")]
    #[serde(with = "serde_big_array::BigArray")]
    pub totals: [AccElem; 60],
    #[serde(rename = "LastMin")]
    pub last_min: i64,
}

impl Default for ReplicationLastHour {
    fn default() -> Self {
        ReplicationLastHour {
            totals: std::array::from_fn(|_| AccElem::default()),
            last_min: 0,
        }
    }
}

impl ReplicationLastHour {
    /// Merge data of two ReplicationLastHour structure
    pub fn merge(&self, other: &ReplicationLastHour) -> ReplicationLastHour {
        // value receivers in Go: work on copies
        let mut replication_last_hour = self.clone();
        let mut other = other.clone();
        let mut merged = ReplicationLastHour::default();
        if replication_last_hour.last_min > other.last_min {
            other.forward_to(replication_last_hour.last_min);
            merged.last_min = replication_last_hour.last_min;
        } else {
            replication_last_hour.forward_to(other.last_min);
            merged.last_min = other.last_min;
        }

        for i in 0..merged.totals.len() {
            merged.totals[i] = AccElem {
                total: replication_last_hour.totals[i].total + other.totals[i].total,
                n: replication_last_hour.totals[i].n + other.totals[i].n,
                size: replication_last_hour.totals[i].size + other.totals[i].size,
            };
        }
        merged
    }

    /// Add  a new duration data
    pub fn addsize(&mut self, sz: i64) {
        let minutes = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64
            / 60;
        self.forward_to(minutes);
        let win_idx = minutes % 60;
        self.totals[win_idx as usize].merge(AccElem { total: minutes, size: sz, n: 1 });
        self.last_min = minutes;
    }

    /// Merge all recorded counts of last hour into one
    pub fn get_total(&self) -> AccElem {
        let mut replication_last_hour = self.clone();
        let mut res = AccElem::default();
        let minutes = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64
            / 60;
        replication_last_hour.forward_to(minutes);
        for element in replication_last_hour.totals[..].iter() {
            res.merge(element.clone());
        }
        res
    }

    /// forwardTo time t, clearing any entries in between.
    pub fn forward_to(&mut self, timestamp: i64) {
        if self.last_min >= timestamp {
            return;
        }
        if timestamp - self.last_min >= 60 {
            self.totals = std::array::from_fn(|_| AccElem::default());
            return;
        }
        while self.last_min != timestamp {
            // Clear next element.
            let index = (self.last_min + 1) % 60;
            self.totals[index as usize] = AccElem::default();
            self.last_min += 1;
        }
    }
}

// RStat has replication error stats
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RStat {
    #[serde(rename = "count")]
    pub count: i64,
    #[serde(rename = "bytes")]
    pub bytes: i64,
}

// RTimedMetrics has replication error stats for various time windows
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct RTimedMetrics {
    #[serde(rename = "lastHour")]
    pub last_hour: ReplicationLastHour,
    #[serde(rename = "sinceUptime")]
    pub since_uptime: RStat,
    #[serde(rename = "LastMinute")]
    pub last_minute: ReplicationLastMinute,
    // Error counts
    #[serde(rename = "errCounts")]
    pub err_counts: HashMap<String, i32>, // Count of credential errors
}

impl RTimedMetrics {
    pub fn string(&self) -> String {
        let runtime = self;
        let metric = runtime.to_metric();
        format!("Errors in LastMinute: {}, LastHour: {}, SinceUptime: {}", metric.last_minute.count, metric.last_hour.count, metric.totals.count)
    }

    pub fn to_metric(&self) -> admin_types::TimedErrStats {
        let runtime = self;
        // (rt == nil is not representable)
        let mut err_counts: HashMap<String, i32> = HashMap::new();
        err_counts.extend(runtime.err_counts.iter().map(|(k, value)| (k.clone(), *value)));
        let minute_totals = runtime.last_minute.get_total();
        let hour_totals = runtime.last_hour.get_total();
        admin_types::TimedErrStats {
            last_minute: admin_types::RStat {
                count: minute_totals.n as f64,
                bytes: minute_totals.size,
            },
            last_hour: admin_types::RStat {
                count: hour_totals.n as f64,
                bytes: hour_totals.size,
            },
            totals: admin_types::RStat {
                count: runtime.since_uptime.count as f64,
                bytes: runtime.since_uptime.bytes,
            },
            err_counts: err_counts,
        }
    }

    pub fn addsize(&mut self, size: i64, err: Option<&Error>) {
        let runtime = self;
        // failures seen since uptime
        runtime.since_uptime.bytes += size; // atomic.AddInt64
        runtime.since_uptime.count += 1; // atomic.AddInt64
        runtime.last_minute.addsize(size);
        runtime.last_hour.addsize(size);
        if let Some(err) = err
            && s3c::to_error_response(err).code == "AccessDenied" {
                *runtime.err_counts.entry("AccessDenied".to_string()).or_insert(0) += 1;
            }
    }

    pub fn merge(&self, other: &RTimedMetrics) -> RTimedMetrics {
        let runtime = self;
        let mut n = RTimedMetrics::default();
        n.since_uptime.bytes = runtime.since_uptime.bytes + other.since_uptime.bytes;
        n.since_uptime.count = runtime.since_uptime.count + other.since_uptime.count;

        n.last_minute = n.last_minute.merge(&runtime.last_minute);
        n.last_minute = n.last_minute.merge(&other.last_minute);
        n.last_hour = n.last_hour.merge(&runtime.last_hour);
        n.last_hour = n.last_hour.merge(&other.last_hour);
        n.err_counts = HashMap::new();
        n.err_counts.extend(runtime.err_counts.iter().map(|(k, value)| (k.clone(), *value)));
        for (k, value) in other.err_counts.iter() {
            *n.err_counts.entry(k.clone()).or_insert(0) += *value;
        }
        n
    }
}
