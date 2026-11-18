#![warn(unused_must_use)]
//! madmin-go v3 performance test types: speedtest (object / drive), netperf, site netperf, client perf.
use crate::prelude::*;
use std::time::Duration as StdDuration;

/// Go time.Duration as integer nanoseconds.
mod dur_ns {
    use super::*;
    pub fn serialize<S: serde::Serializer>(value: &StdDuration, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_i64(value.as_nanos() as i64)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<StdDuration, D::Error> {
        let n = i64::deserialize(deserializer)?;
        Ok(StdDuration::from_nanos(n.max(0) as u64))
    }
}


// ---------------------------------------------------------------------------
// Client perf (client -> server "dev null" test)
// ---------------------------------------------------------------------------

fn is_zero_i64(value: &i64) -> bool {
    *value == 0
}

/// ClientPerfExtraTime - extra time (ns) the last client perf test had to wait for the lock.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClientPerfExtraTime {
    #[serde(rename = "dur", skip_serializing_if = "is_zero_i64")]
    pub time_spent: i64,
}

// ---------------------------------------------------------------------------
// Timings / TimeDurations
// ---------------------------------------------------------------------------

/// Timings captures all latency metrics (milliseconds).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timings {
    #[serde(rename = "avg")]
    pub avg: u64, // Average duration per sample
    #[serde(rename = "p50")]
    pub p50: u64, // 50th %ile
    #[serde(rename = "p75")]
    pub p75: u64, // 75th %ile
    #[serde(rename = "p95")]
    pub p95: u64, // 95th %ile
    #[serde(rename = "p99")]
    pub p99: u64, // 99th %ile
    #[serde(rename = "p999")]
    pub p999: u64, // 99.9th %ile
    #[serde(rename = "l5p")]
    pub long5p: u64, // Average duration of the longest 5%
    #[serde(rename = "s5p")]
    pub short5p: u64, // Average duration of the shortest 5%
    #[serde(rename = "max")]
    pub max: u64, // Highest duration
    #[serde(rename = "min")]
    pub min: u64, // Lowest duration
    #[serde(rename = "sdev")]
    pub std_dev: u64, // Standard deviation among all samples
    #[serde(rename = "range")]
    pub range: u64, // The spread between the smallest and the largest duration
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
    fn from(value: Vec<StdDuration>) -> Self {
        TimeDurations(value)
    }
}
impl Extend<StdDuration> for TimeDurations {
    fn extend<I: IntoIterator<Item = StdDuration>>(&mut self, iter: I) {
        self.0.extend(iter)
    }
}

impl Serialize for TimeDurations {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;
        let mut seq = serializer.serialize_seq(Some(self.0.len()))?;
        for duration in self.0.iter() {
            seq.serialize_element(&(duration.as_nanos() as i64))?;
        }
        seq.end()
    }
}
impl<'de> Deserialize<'de> for TimeDurations {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let value: Option<Vec<i64>> = Option::deserialize(deserializer)?;
        Ok(TimeDurations(value.unwrap_or_default().into_iter().map(|n| StdDuration::from_nanos(n.max(0) as u64)).collect()))
    }
}

impl TimeDurations {
    /// Measure - calculate the latency metrics of the durations.
    pub fn measure(&self) -> Timings {
        if self.0.is_empty() {
            return Timings::default();
        }
        let sorted = SortedDurations::new(self.0.clone());
        let nanos = |duration: StdDuration| -> u64 { duration.as_nanos() as u64 }; // Go: uint64(time.Duration), i.e. nanoseconds

        let avg = sorted.average();
        let stddev = sorted.standard_deviation(avg);
        let (long_avg, short_avg) = sorted.extremes_average();
        let (min, max) = (sorted.min(), sorted.max());

        Timings {
            avg: nanos(avg),
            p50: nanos(sorted.percentile(0.50)),
            p75: nanos(sorted.percentile(0.75)),
            p95: nanos(sorted.percentile(0.95)),
            p99: nanos(sorted.percentile(0.99)),
            p999: nanos(sorted.percentile(0.999)),
            long5p: nanos(long_avg),
            short5p: nanos(short_avg),
            max: nanos(max),
            min: nanos(min),
            std_dev: nanos(stddev),
            range: nanos(max - min),
        }
    }
}

/// Durations in ascending order, never empty: the order is what the percentiles and the extremes read.
struct SortedDurations(Vec<StdDuration>);

impl SortedDurations {
    fn new(mut durations: Vec<StdDuration>) -> Self {
        assert!(!durations.is_empty(), "the statistics of no durations are undefined");
        durations.sort();
        SortedDurations(durations)
    }

    fn min(&self) -> StdDuration {
        self.0[0]
    }

    fn max(&self) -> StdDuration {
        self.0[self.0.len() - 1]
    }

    fn average(&self) -> StdDuration {
        let total: StdDuration = self.0.iter().sum();
        total / (self.0.len() as u32)
    }

    // The duration at the rank `percentile` (0.0 to 1.0) of the sorted durations.
    fn percentile(&self, percentile: f64) -> StdDuration {
        self.0[((percentile * self.0.len() as f64) as usize).min(self.0.len() - 1)]
    }

    // standardDeviation of the durations around their average.
    fn standard_deviation(&self, avg: StdDuration) -> StdDuration {
        let avg_f = avg.as_secs_f64();
        let mut sq = 0f64;
        for duration in self.0.iter() {
            let diff = duration.as_secs_f64() - avg_f;
            sq += diff * diff;
        }
        StdDuration::from_secs_f64((sq / self.0.len() as f64).sqrt())
    }

    // extremesAverage is the average of the longest and of the shortest 5% of the sorted durations (at least one each).
    fn extremes_average(&self) -> (StdDuration, StdDuration) {
        let n = self.0.len();
        let count = (n / 20).max(1);
        let long_sum: StdDuration = self.0[n - count..].iter().sum();
        let short_sum: StdDuration = self.0[..count].iter().sum();
        (long_sum / (count as u32), short_sum / (count as u32))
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
    pub endpoint: String,
    #[serde(rename = "throughputPerSec")]
    pub throughput_per_sec: u64,
    #[serde(rename = "objectsPerSec")]
    pub objects_per_sec: u64,
    #[serde(rename = "err")]
    pub err: String,
}

/// SpeedTestStats - throughput / latency of GET or PUT operations.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeedTestStats {
    #[serde(rename = "throughputPerSec")]
    pub throughput_per_sec: u64,
    #[serde(rename = "objectsPerSec")]
    pub objects_per_sec: u64,
    #[serde(rename = "responseTime")]
    pub response: Timings,
    #[serde(rename = "ttfb")]
    pub ttfb: Timings,
    #[serde(rename = "servers", serialize_with = "nil_when_empty", deserialize_with = "empty_when_nil")]
    pub servers: Vec<SpeedTestStatServer>,
}

/// Go appends to a nil slice: before the first server result `servers` is `null`, never `[]`.
fn nil_when_empty<S: serde::Serializer>(value: &[SpeedTestStatServer], serializer: S) -> std::result::Result<S::Ok, S::Error> {
    if value.is_empty() {
        return serializer.serialize_none();
    }
    serializer.collect_seq(value)
}

fn empty_when_nil<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Vec<SpeedTestStatServer>, D::Error> {
    Ok(Option::<Vec<SpeedTestStatServer>>::deserialize(deserializer)?.unwrap_or_default())
}

/// SpeedTestResult - result of an object speedtest.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeedTestResult {
    #[serde(rename = "version")]
    pub version: String,
    #[serde(rename = "servers")]
    pub servers: isize,
    #[serde(rename = "disks")]
    pub disks: usize,
    #[serde(rename = "size")]
    pub size: isize,
    #[serde(rename = "concurrent")]
    pub concurrent: isize,
    #[serde(rename = "PUTStats")]
    pub put_stats: SpeedTestStats,
    #[serde(rename = "GETStats")]
    pub get_stats: SpeedTestStats,
}

// ---------------------------------------------------------------------------
// Drive speedtest
// ---------------------------------------------------------------------------

/// DriveSpeedTestOpts provide configurable options for drive speedtest
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DriveSpeedTestOpts {
    #[serde(rename = "Serial")]
    pub serial: bool, // Run speed tests one drive at a time
    #[serde(rename = "BlockSize")]
    pub block_size: u64, // BlockSize for read/write (default 4MiB)
    #[serde(rename = "FileSize")]
    pub file_size: u64, // Total fileSize to write and read (default 1GiB)
}

/// DrivePerf - result of the speed test of a single drive.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DrivePerf {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "readThroughput")]
    pub read_throughput: u64,
    #[serde(rename = "writeThroughput")]
    pub write_throughput: u64,
    #[serde(rename = "error", skip_serializing_if = "String::is_empty")]
    pub error: String,
}

/// DriveSpeedTestResult - result of the drive speed test of one node.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DriveSpeedTestResult {
    #[serde(rename = "version")]
    pub version: String,
    #[serde(rename = "endpoint")]
    pub endpoint: String,
    #[serde(rename = "drivePerf", skip_serializing_if = "Vec::is_empty")]
    pub drive_perf: Vec<DrivePerf>,
    #[serde(rename = "string", skip_serializing_if = "String::is_empty")]
    pub error: String,
}

// ---------------------------------------------------------------------------
// Netperf
// ---------------------------------------------------------------------------

/// NetperfNodeResult - stats from each server
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetperfNodeResult {
    #[serde(rename = "endpoint")]
    pub endpoint: String,
    #[serde(rename = "tx")]
    pub tx: u64,
    #[serde(rename = "rx")]
    pub rx: u64,
    #[serde(rename = "error", skip_serializing_if = "String::is_empty")]
    pub error: String,
}

/// NetperfResult - aggregate results from all servers
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetperfResult {
    #[serde(rename = "nodeResults")]
    pub node_results: Vec<NetperfNodeResult>,
}

/// SiteNetPerfNodeResult - stats from each server (site replication netperf)
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SiteNetPerfNodeResult {
    #[serde(rename = "endpoint")]
    pub endpoint: String,
    #[serde(rename = "tx")]
    pub tx: u64, // transfer rate in bytes
    #[serde(rename = "txTotalDuration", with = "dur_ns")]
    pub tx_total_duration: StdDuration, // time duration in ns
    #[serde(rename = "rx")]
    pub rx: u64, // received rate in bytes
    #[serde(rename = "rxTotalDuration", with = "dur_ns")]
    pub rx_total_duration: StdDuration, // time duration in ns
    #[serde(rename = "totalConn")]
    pub total_conn: u64,
    #[serde(rename = "error", skip_serializing_if = "String::is_empty")]
    pub error: String,
}

/// SiteNetPerfResult - aggregate results from all servers (site replication netperf)
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SiteNetPerfResult {
    #[serde(rename = "nodeResults")]
    pub node_results: Vec<SiteNetPerfNodeResult>,
}
