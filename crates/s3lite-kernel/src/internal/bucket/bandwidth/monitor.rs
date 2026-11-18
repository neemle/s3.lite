//! PORT OF go-src/internal/bucket/bandwidth/monitor.go (215 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_rt::supervisor::spawn_supervised;
use std::time::Instant;
use tokio_util::sync::CancellationToken;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

//go:generate msgp -file=$GOFILE -unexported

//msgp:ignore bucketThrottle Monitor

/// Minimal port of golang.org/x/time/rate Limiter (token bucket).
// TODO(port): golang.org/x/time/rate - simplified reimplementation
pub mod rate {
    use super::*;
    use tokio_util::sync::CancellationToken;

    pub type Limit = f64;

    pub(crate) struct Limiter {
        pub limit: Limit,
        pub burst: i64,
        pub state: parking_lot::Mutex<(f64, std::time::Instant)>,
    }

    pub(crate) fn NewLimiter(r: Limit, b: i64) -> Limiter {
        Limiter { limit: r, burst: b, state: parking_lot::Mutex::new((b as f64, std::time::Instant::now())) }
    }

    impl Limiter {
        fn advance(&self, st: &mut (f64, std::time::Instant)) {
            let now = std::time::Instant::now();
            let el = now.duration_since(st.1).as_secs_f64();
            st.0 = f64::min(self.burst as f64, st.0 + el * self.limit);
            st.1 = now;
        }

        pub(crate) fn Burst(&self) -> i64 {
            self.burst
        }

        /// Tokens returns the number of tokens available now.
        pub fn Tokens(&self) -> f64 {
            let mut st = self.state.lock();
            self.advance(&mut st);
            st.0
        }

        pub(crate) async fn WaitN(&self, ctx: &CancellationToken, n: isize) -> Result<()> {
            let n = n as i64;
            if n > self.burst {
                return Err(anyhow!("rate: Wait(n={}) exceeds limiter's burst {}", n, self.burst));
            }
            if self.limit <= 0.0 && n > 0 {
                return Err(anyhow!("rate: Wait(n={}) would exceed context deadline", n));
            }
            let wait = self.reserve(n);
            self.sleepOrGiveBack(ctx, wait, n).await
        }

        /// Takes `n` tokens and returns for how many seconds the caller has to wait for them.
        fn reserve(&self, n: i64) -> f64 {
            let mut st = self.state.lock();
            self.advance(&mut st);
            st.0 -= n as f64;
            if st.0 < 0.0 { -st.0 / self.limit } else { 0.0 }
        }

        /// Sleeps `wait` seconds; when `ctx` is canceled first the `n` reserved tokens are given back.
        async fn sleepOrGiveBack(&self, ctx: &CancellationToken, wait: f64, n: i64) -> Result<()> {
            if wait <= 0.0 {
                return Ok(());
            }
            let canceled = tokio::select! {
                _ = tokio::time::sleep(std::time::Duration::from_secs_f64(wait)) => false,
                _ = ctx.cancelled() => true,
            };
            if canceled {
                // give back reserved tokens
                self.state.lock().0 += n as f64;
                return Err(anyhow!("context canceled"));
            }
            Ok(())
        }
    }
}

pub struct bucketThrottle {
    pub(crate) Limiter: Option<Arc<rate::Limiter>>, // embedded *rate.Limiter
    pub NodeBandwidthPerSec: i64,
}

impl Default for bucketThrottle {
    fn default() -> Self {
        bucketThrottle { Limiter: None, NodeBandwidthPerSec: 0 }
    }
}

/// Monitor holds the state of the global bucket monitor
pub struct Monitor {
    // tlock (mutex for bucket throttling) is folded into bucketsThrottle
    pub bucketsThrottle: parking_lot::RwLock<HashMap<BucketOptions, Arc<parking_lot::RwLock<bucketThrottle>>>>,
    // mlock (mutex for bucket measurement) is folded into bucketsMeasurement
    pub bucketsMeasurement: parking_lot::RwLock<HashMap<BucketOptions, Arc<bucketMeasurement>>>, // Buckets with objects in flight

    pub bucketMovingAvgTicker: parking_lot::Mutex<Option<tokio::time::Interval>>, // Ticker for calculating moving averages
    pub ctx: CancellationToken, // Context for generate
    pub NodeCount: u64,
}

/// NewMonitor returns a monitor with defaults.
pub fn NewMonitor(ctx: CancellationToken, numNodes: u64) -> Arc<Monitor> {
    let m = Arc::new(Monitor {
        bucketsMeasurement: parking_lot::RwLock::new(HashMap::new()),
        bucketsThrottle: parking_lot::RwLock::new(HashMap::new()),
        bucketMovingAvgTicker: parking_lot::Mutex::new(Some(tokio::time::interval(Duration::from_secs(2)))),
        ctx,
        NodeCount: numNodes,
    });
    let m2 = m.clone();
    spawn_supervised("bandwidth moving average", m.ctx.clone(), move || {
        let m2 = m2.clone();
        async move { m2.trackEWMA().await }
    });
    m
}

impl Monitor {
    pub(crate) fn updateMeasurement(&self, opts: &BucketOptions, bytes: u64) {
        let mut mlock = self.bucketsMeasurement.write();

        let tm = mlock.get(opts).cloned().unwrap_or_else(|| Arc::new(bucketMeasurement::default()));
        tm.incrementBytes(bytes);
        mlock.insert(opts.clone(), tm);
    }
}

/// SelectionFunction for buckets
pub(crate) type SelectionFunction = Box<dyn Fn(&str) -> bool + Send + Sync>;

/// SelectBuckets will select all the buckets passed in.
pub fn SelectBuckets(buckets: Vec<String>) -> SelectionFunction {
    if buckets.len() == 0 {
        return Box::new(|_bucket: &str| true);
    }
    Box::new(move |bucket: &str| buckets.iter().any(|b| b == bucket))
}

/// Details for the measured bandwidth
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Details {
    #[serde(rename = "limitInBits")]
    pub LimitInBytesPerSecond: i64,
    #[serde(rename = "currentBandwidth")]
    pub CurrentBandwidthInBytesPerSecond: f64,
}

/// BucketBandwidthReport captures the details for all buckets.
// TODO(port): JSON map keyed by struct (BucketOptions) is not valid serde_json; needs custom key encoding
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BucketBandwidthReport {
    #[serde(rename = "bucketStats", default, skip_serializing_if = "HashMap::is_empty")]
    pub BucketStats: HashMap<BucketOptions, Details>,
}

impl Monitor {
    /// GetReport gets the report for all bucket bandwidth details.
    pub fn GetReport(&self, selectBucket: &SelectionFunction) -> BucketBandwidthReport {
        // mlock.RLock is taken inside getReport (lock folded into the map)
        self.getReport(selectBucket)
    }

    pub(crate) fn getReport(&self, selectBucket: &SelectionFunction) -> BucketBandwidthReport {
        let mut report = BucketBandwidthReport { BucketStats: HashMap::new() };
        let mlock = self.bucketsMeasurement.read();
        for (bucketOpts, bucketMeasurement) in mlock.iter() {
            if !selectBucket(&bucketOpts.Name) {
                continue;
            }
            let tlock = self.bucketsThrottle.read();
            if let Some(tgtThrottle) = tlock.get(bucketOpts) {
                let currBw = bucketMeasurement.getExpMovingAvgBytesPerSecond();
                report.BucketStats.insert(
                    bucketOpts.clone(),
                    Details {
                        LimitInBytesPerSecond: tgtThrottle.read().NodeBandwidthPerSec * (self.NodeCount as i64),
                        CurrentBandwidthInBytesPerSecond: currBw,
                    },
                );
            }
        }
        report
    }

    pub async fn trackEWMA(&self) {
        // A restart after a panic finds the ticker taken: start a fresh one.
        let taken = self.bucketMovingAvgTicker.lock().take();
        let mut ticker = taken.unwrap_or_else(|| tokio::time::interval(Duration::from_secs(2)));
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    self.updateMovingAvg();
                }
                _ = self.ctx.cancelled() => {
                    return;
                }
            }
        }
    }

    pub fn updateMovingAvg(&self) {
        let mlock = self.bucketsMeasurement.write();
        for (_, bucketMeasurement) in mlock.iter() {
            bucketMeasurement.updateExponentialMovingAverage(Instant::now());
        }
    }

    pub fn init(&self, opts: &BucketOptions) {
        let mut mlock = self.bucketsMeasurement.write();

        if !mlock.contains_key(opts) {
            mlock.insert(opts.clone(), Arc::new(newBucketMeasurement(Instant::now())));
        }
    }

    /// DeleteBucket deletes monitoring the 'bucket'
    pub fn DeleteBucket(&self, bucket: &str) {
        {
            let mut tlock = self.bucketsThrottle.write();
            tlock.retain(|opts, _| !(opts.Name == bucket));
        }

        {
            let mut mlock = self.bucketsMeasurement.write();
            mlock.retain(|opts, _| !(opts.Name == bucket));
        }
    }

    /// DeleteBucketThrottle deletes monitoring for a bucket's target
    pub fn DeleteBucketThrottle(&self, bucket: &str, arn: &str) {
        let key = BucketOptions { Name: bucket.to_string(), ReplicationARN: arn.to_string() };
        self.bucketsThrottle.write().remove(&key);
        self.bucketsMeasurement.write().remove(&key);
    }

    /// throttle returns currently configured throttle for this bucket
    pub fn throttle(&self, opts: &BucketOptions) -> Option<Arc<parking_lot::RwLock<bucketThrottle>>> {
        let tlock = self.bucketsThrottle.read();
        tlock.get(opts).cloned()
    }

    /// SetBandwidthLimit sets the bandwidth limit for a bucket
    pub fn SetBandwidthLimit(&self, bucket: &str, arn: &str, limit: i64) {
        let mut tlock = self.bucketsThrottle.write();
        let limitBytes = limit / (self.NodeCount as i64);
        let key = BucketOptions { Name: bucket.to_string(), ReplicationARN: arn.to_string() };
        let throttle =
            tlock.get(&key).cloned().unwrap_or_else(|| Arc::new(parking_lot::RwLock::new(bucketThrottle::default())));
        {
            let mut t = throttle.write();
            t.NodeBandwidthPerSec = limitBytes;
            t.Limiter = Some(Arc::new(rate::NewLimiter(limitBytes as f64, limitBytes)));
        }
        tlock.insert(key, throttle);
    }

    /// IsThrottled returns true if a bucket has bandwidth throttling enabled.
    pub fn IsThrottled(&self, bucket: &str, arn: &str) -> bool {
        let tlock = self.bucketsThrottle.read();
        tlock.contains_key(&BucketOptions { Name: bucket.to_string(), ReplicationARN: arn.to_string() })
    }
}
