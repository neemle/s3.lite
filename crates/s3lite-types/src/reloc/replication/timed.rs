//! Timed replication counters (last minute / last hour / since uptime) shared by the bucket and site replication stats.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::domain::types::last_minute::*;

/// ReplicationLastMinute has last minute replication counters
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ReplicationLastMinute {
    pub LastMinute: lastMinuteLatency,
}

impl ReplicationLastMinute {
    pub fn merge(&self, other: &ReplicationLastMinute) -> ReplicationLastMinute {
        let nl = ReplicationLastMinute { LastMinute: self.LastMinute.merge(other.LastMinute) };
        nl
    }

    pub fn addsize(&mut self, n: i64) {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        self.LastMinute.addAll(t - 1, AccElem { Total: t - 1, Size: n, N: 1 });
    }

    pub fn String(&self) -> String {
        let t = self.getTotal();
        format!("ReplicationLastMinute sz= {}, n={} , dur={}", t.Size, t.N, t.Total)
    }

    pub fn getTotal(&self) -> AccElem {
        let mut lm = self.LastMinute; // lastMinuteLatency is Copy; getTotal forwards the window
        lm.getTotal()
    }
}

/// ReplicationLastHour keeps track of replication counts over the last hour
#[derive(Clone, Serialize, Deserialize)]
pub struct ReplicationLastHour {
    #[serde(with = "serde_big_array::BigArray")]
    pub Totals: [AccElem; 60],
    pub LastMin: i64,
}

impl Default for ReplicationLastHour {
    fn default() -> Self {
        ReplicationLastHour {
            Totals: std::array::from_fn(|_| AccElem::default()),
            LastMin: 0,
        }
    }
}

impl ReplicationLastHour {
    /// Merge data of two ReplicationLastHour structure
    pub fn merge(&self, o: &ReplicationLastHour) -> ReplicationLastHour {
        // value receivers in Go: work on copies
        let mut l = self.clone();
        let mut o = o.clone();
        let mut merged = ReplicationLastHour::default();
        if l.LastMin > o.LastMin {
            o.forwardTo(l.LastMin);
            merged.LastMin = l.LastMin;
        } else {
            l.forwardTo(o.LastMin);
            merged.LastMin = o.LastMin;
        }

        for i in 0..merged.Totals.len() {
            merged.Totals[i] = AccElem {
                Total: l.Totals[i].Total + o.Totals[i].Total,
                N: l.Totals[i].N + o.Totals[i].N,
                Size: l.Totals[i].Size + o.Totals[i].Size,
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
        self.forwardTo(minutes);
        let winIdx = minutes % 60;
        self.Totals[winIdx as usize].merge(AccElem { Total: minutes, Size: sz, N: 1 });
        self.LastMin = minutes;
    }

    /// Merge all recorded counts of last hour into one
    pub fn getTotal(&self) -> AccElem {
        let mut l = self.clone();
        let mut res = AccElem::default();
        let minutes = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64
            / 60;
        l.forwardTo(minutes);
        for elem in l.Totals[..].iter() {
            res.merge(elem.clone());
        }
        res
    }

    /// forwardTo time t, clearing any entries in between.
    pub fn forwardTo(&mut self, t: i64) {
        if self.LastMin >= t {
            return;
        }
        if t - self.LastMin >= 60 {
            self.Totals = std::array::from_fn(|_| AccElem::default());
            return;
        }
        while self.LastMin != t {
            // Clear next element.
            let idx = (self.LastMin + 1) % 60;
            self.Totals[idx as usize] = AccElem::default();
            self.LastMin += 1;
        }
    }
}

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
            if s3c::ToErrorResponse(err).Code == "AccessDenied" {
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
