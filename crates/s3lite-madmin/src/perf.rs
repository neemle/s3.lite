#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
//! madmin-go v3 performance test types: speedtest (object / drive), netperf, site netperf, client perf.
use crate::prelude::*;
use std::time::Duration as StdDuration;

/// Go time.Duration as integer nanoseconds.
mod dur_ns {
    use super::*;
    pub fn serialize<S: serde::Serializer>(v: &StdDuration, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_i64(v.as_nanos() as i64)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<StdDuration, D::Error> {
        let n = i64::deserialize(d)?;
        Ok(StdDuration::from_nanos(n.max(0) as u64))
    }
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

// ---------------------------------------------------------------------------
// Client perf (client -> server "dev null" test)
// ---------------------------------------------------------------------------

/// MaxClientPerfTimeout is the maximum duration of a client perf test.
pub const MaxClientPerfTimeout: StdDuration = StdDuration::from_secs(5 * 60);

fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}

/// ClientPerfExtraTime - extra time (ns) the last client perf test had to wait for the lock.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClientPerfExtraTime {
    #[serde(rename = "dur", skip_serializing_if = "is_zero_i64")]
    pub TimeSpent: i64,
}

// ---------------------------------------------------------------------------
// Timings / TimeDurations
// ---------------------------------------------------------------------------

/// Timings captures all latency metrics (milliseconds).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timings {
    #[serde(rename = "avg")]
    pub Avg: u64, // Average duration per sample
    #[serde(rename = "p50")]
    pub P50: u64, // 50th %ile
    #[serde(rename = "p75")]
    pub P75: u64, // 75th %ile
    #[serde(rename = "p95")]
    pub P95: u64, // 95th %ile
    #[serde(rename = "p99")]
    pub P99: u64, // 99th %ile
    #[serde(rename = "p999")]
    pub P999: u64, // 99.9th %ile
    #[serde(rename = "l5p")]
    pub Long5p: u64, // Average duration of the longest 5%
    #[serde(rename = "s5p")]
    pub Short5p: u64, // Average duration of the shortest 5%
    #[serde(rename = "max")]
    pub Max: u64, // Highest duration
    #[serde(rename = "min")]
    pub Min: u64, // Lowest duration
    #[serde(rename = "sdev")]
    pub StdDev: u64, // Standard deviation among all samples
    #[serde(rename = "range")]
    pub Range: u64, // The spread between the smallest and the largest duration
}

/// TimeDurations is a list of durations (Go: `type TimeDurations []time.Duration`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TimeDurations(pub Vec<StdDuration>);

impl std::ops::Deref for TimeDurations {
    type Target = Vec<StdDuration>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl std::ops::DerefMut for TimeDurations {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
impl From<Vec<StdDuration>> for TimeDurations {
    fn from(v: Vec<StdDuration>) -> Self {
        TimeDurations(v)
    }
}
impl Extend<StdDuration> for TimeDurations {
    fn extend<I: IntoIterator<Item = StdDuration>>(&mut self, iter: I) {
        self.0.extend(iter)
    }
}

impl Serialize for TimeDurations {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;
        let mut seq = s.serialize_seq(Some(self.0.len()))?;
        for d in self.0.iter() {
            seq.serialize_element(&(d.as_nanos() as i64))?;
        }
        seq.end()
    }
}
impl<'de> Deserialize<'de> for TimeDurations {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let v: Option<Vec<i64>> = Option::deserialize(d)?;
        Ok(TimeDurations(v.unwrap_or_default().into_iter().map(|n| StdDuration::from_nanos(n.max(0) as u64)).collect()))
    }
}

impl TimeDurations {
    /// Measure - calculate the latency metrics of the durations.
    pub fn Measure(&self) -> Timings {
        if self.0.len() == 0 {
            return Timings::default();
        }
        let mut d: Vec<StdDuration> = self.0.clone();
        d.sort();
        let n = d.len();
        let ms = |x: StdDuration| -> u64 { x.as_nanos() as u64 }; // Go: uint64(time.Duration), i.e. nanoseconds

        let mut total = StdDuration::default();
        for v in d.iter() {
            total += *v;
        }
        let avg = total / (n as u32);

        // standard deviation
        let avgF = avg.as_secs_f64();
        let mut sq = 0f64;
        for v in d.iter() {
            let diff = v.as_secs_f64() - avgF;
            sq += diff * diff;
        }
        let stddev = StdDuration::from_secs_f64((sq / n as f64).sqrt());

        let pct = |p: f64| -> StdDuration {
            let mut idx = (p * n as f64) as usize;
            if idx >= n {
                idx = n - 1;
            }
            d[idx]
        };

        // average of the longest / shortest 5%
        let mut cnt = n / 20;
        if cnt == 0 {
            cnt = 1;
        }
        let mut longSum = StdDuration::default();
        for v in d[n - cnt..].iter() {
            longSum += *v;
        }
        let mut shortSum = StdDuration::default();
        for v in d[..cnt].iter() {
            shortSum += *v;
        }

        Timings {
            Avg: ms(avg),
            P50: ms(pct(0.50)),
            P75: ms(pct(0.75)),
            P95: ms(pct(0.95)),
            P99: ms(pct(0.99)),
            P999: ms(pct(0.999)),
            Long5p: ms(longSum / (cnt as u32)),
            Short5p: ms(shortSum / (cnt as u32)),
            Max: ms(d[n - 1]),
            Min: ms(d[0]),
            StdDev: ms(stddev),
            Range: ms(d[n - 1] - d[0]),
        }
    }
}

// ---------------------------------------------------------------------------
// Object speedtest
// ---------------------------------------------------------------------------

/// SpeedTestStatServer - stats of a server in a speedtest.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeedTestStatServer {
    #[serde(rename = "endpoint")]
    pub Endpoint: String,
    #[serde(rename = "throughputPerSec")]
    pub ThroughputPerSec: u64,
    #[serde(rename = "objectsPerSec")]
    pub ObjectsPerSec: u64,
    #[serde(rename = "err")]
    pub Err: String,
}

/// SpeedTestStats - throughput / latency of GET or PUT operations.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeedTestStats {
    #[serde(rename = "throughputPerSec")]
    pub ThroughputPerSec: u64,
    #[serde(rename = "objectsPerSec")]
    pub ObjectsPerSec: u64,
    #[serde(rename = "responseTime")]
    pub Response: Timings,
    #[serde(rename = "ttfb")]
    pub TTFB: Timings,
    #[serde(rename = "servers", serialize_with = "nil_when_empty", deserialize_with = "empty_when_nil")]
    pub Servers: Vec<SpeedTestStatServer>,
}

/// Go appends to a nil slice: before the first server result `servers` is `null`, never `[]`.
fn nil_when_empty<S: serde::Serializer>(v: &[SpeedTestStatServer], s: S) -> std::result::Result<S::Ok, S::Error> {
    if v.is_empty() {
        return s.serialize_none();
    }
    s.collect_seq(v)
}

fn empty_when_nil<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Vec<SpeedTestStatServer>, D::Error> {
    Ok(Option::<Vec<SpeedTestStatServer>>::deserialize(d)?.unwrap_or_default())
}

fn is_default_timings(t: &Timings) -> bool {
    *t == Timings::default()
}

/// SpeedTestResult - result of an object speedtest.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeedTestResult {
    #[serde(rename = "version")]
    pub Version: String,
    #[serde(rename = "servers")]
    pub Servers: isize,
    #[serde(rename = "disks")]
    pub Disks: usize,
    #[serde(rename = "size")]
    pub Size: isize,
    #[serde(rename = "concurrent")]
    pub Concurrent: isize,
    #[serde(rename = "PUTStats")]
    pub PUTStats: SpeedTestStats,
    #[serde(rename = "GETStats")]
    pub GETStats: SpeedTestStats,
}

// ---------------------------------------------------------------------------
// Drive speedtest
// ---------------------------------------------------------------------------

/// DriveSpeedTestOpts provide configurable options for drive speedtest
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DriveSpeedTestOpts {
    #[serde(rename = "Serial")]
    pub Serial: bool, // Run speed tests one drive at a time
    #[serde(rename = "BlockSize")]
    pub BlockSize: u64, // BlockSize for read/write (default 4MiB)
    #[serde(rename = "FileSize")]
    pub FileSize: u64, // Total fileSize to write and read (default 1GiB)
}

/// DrivePerf - result of the speed test of a single drive.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DrivePerf {
    #[serde(rename = "path")]
    pub Path: String,
    #[serde(rename = "readThroughput")]
    pub ReadThroughput: u64,
    #[serde(rename = "writeThroughput")]
    pub WriteThroughput: u64,
    #[serde(rename = "error", skip_serializing_if = "String::is_empty")]
    pub Error: String,
}

/// DriveSpeedTestResult - result of the drive speed test of one node.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DriveSpeedTestResult {
    #[serde(rename = "version")]
    pub Version: String,
    #[serde(rename = "endpoint")]
    pub Endpoint: String,
    #[serde(rename = "drivePerf", skip_serializing_if = "Vec::is_empty")]
    pub DrivePerf: Vec<DrivePerf>,
    #[serde(rename = "string", skip_serializing_if = "String::is_empty")]
    pub Error: String,
}

// ---------------------------------------------------------------------------
// Netperf
// ---------------------------------------------------------------------------

/// NetperfNodeResult - stats from each server
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetperfNodeResult {
    #[serde(rename = "endpoint")]
    pub Endpoint: String,
    #[serde(rename = "tx")]
    pub TX: u64,
    #[serde(rename = "rx")]
    pub RX: u64,
    #[serde(rename = "error", skip_serializing_if = "String::is_empty")]
    pub Error: String,
}

/// NetperfResult - aggregate results from all servers
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetperfResult {
    #[serde(rename = "nodeResults")]
    pub NodeResults: Vec<NetperfNodeResult>,
}

/// SiteNetPerfNodeResult - stats from each server (site replication netperf)
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SiteNetPerfNodeResult {
    #[serde(rename = "endpoint")]
    pub Endpoint: String,
    #[serde(rename = "tx")]
    pub TX: u64, // transfer rate in bytes
    #[serde(rename = "txTotalDuration", with = "dur_ns")]
    pub TXTotalDuration: StdDuration, // time duration in ns
    #[serde(rename = "rx")]
    pub RX: u64, // received rate in bytes
    #[serde(rename = "rxTotalDuration", with = "dur_ns")]
    pub RXTotalDuration: StdDuration, // time duration in ns
    #[serde(rename = "totalConn")]
    pub TotalConn: u64,
    #[serde(rename = "error", skip_serializing_if = "String::is_empty")]
    pub Error: String,
}

/// SiteNetPerfResult - aggregate results from all servers (site replication netperf)
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SiteNetPerfResult {
    #[serde(rename = "nodeResults")]
    pub NodeResults: Vec<SiteNetPerfNodeResult>,
}
