//! PORT OF go-src/internal/bucket/bandwidth/monitor.go (215 lines)
#![warn(unused_must_use)]
use crate::internal::bucket::bandwidth::measurement::{BucketMeasurement, new_bucket_measurement};
use crate::internal::bucket::bandwidth::reader::BucketOptions;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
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
pub(crate) mod rate {
    use anyhow::anyhow;
use crate::prelude::Result;
    use tokio_util::sync::CancellationToken;

    pub(crate) type Limit = f64;

    pub(crate) struct Limiter {
        pub limit: Limit,
        pub burst: i64,
        pub state: parking_lot::Mutex<(f64, std::time::Instant)>,
    }

    pub(crate) fn new_limiter(limit: Limit, burst: i64) -> Limiter {
        Limiter { limit: limit, burst: burst, state: parking_lot::Mutex::new((burst as f64, std::time::Instant::now())) }
    }

    impl Limiter {
        fn advance(&self, state: &mut (f64, std::time::Instant)) {
            let now = std::time::Instant::now();
            let el = now.duration_since(state.1).as_secs_f64();
            state.0 = f64::min(self.burst as f64, state.0 + el * self.limit);
            state.1 = now;
        }

        pub(crate) fn burst(&self) -> i64 {
            self.burst
        }

        /// Tokens returns the number of tokens available now.
        pub(crate) fn tokens(&self) -> f64 {
            let mut st = self.state.lock();
            self.advance(&mut st);
            st.0
        }

        pub(crate) async fn wait_n(&self, ctx: &CancellationToken, n: isize) -> Result<()> {
            let n = n as i64;
            if n > self.burst {
                return Err(anyhow!("rate: Wait(n={}) exceeds limiter's burst {}", n, self.burst));
            }
            if ctx.is_cancelled() {
                return Err(anyhow!("context canceled"));
            }
            if self.limit <= 0.0 && n > 0 {
                return Err(anyhow!("rate: Wait(n={}) would exceed context deadline", n));
            }
            let wait = self.reserve(n);
            self.sleep_or_give_back(ctx, wait, n).await
        }

        /// Takes `n` tokens and returns for how many seconds the caller has to wait for them.
        fn reserve(&self, n: i64) -> f64 {
            let mut st = self.state.lock();
            self.advance(&mut st);
            st.0 -= n as f64;
            if st.0 < 0.0 { -st.0 / self.limit } else { 0.0 }
        }

        /// Sleeps `wait` seconds; when `ctx` is canceled first the `n` reserved tokens are given back.
        async fn sleep_or_give_back(&self, ctx: &CancellationToken, wait: f64, n: i64) -> Result<()> {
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

pub struct BucketThrottle {
    pub(crate) limiter: Arc<rate::Limiter>, // embedded *rate.Limiter
    pub node_bandwidth_per_sec: i64,
}

/// Monitor holds the state of the global bucket monitor
pub struct Monitor {
    // tlock (mutex for bucket throttling) is folded into bucketsThrottle
    pub buckets_throttle: parking_lot::RwLock<HashMap<BucketOptions, Arc<parking_lot::RwLock<BucketThrottle>>>>,
    // mlock (mutex for bucket measurement) is folded into bucketsMeasurement
    pub buckets_measurement: parking_lot::RwLock<HashMap<BucketOptions, Arc<BucketMeasurement>>>, // Buckets with objects in flight

    pub bucket_moving_avg_ticker: parking_lot::Mutex<Option<tokio::time::Interval>>, // Ticker for calculating moving averages
    pub ctx: CancellationToken, // Context for generate
    pub node_count: u64,
}

/// NewMonitor returns a monitor with defaults.
pub fn new_monitor(ctx: CancellationToken, num_nodes: u64) -> Arc<Monitor> {
    let monitor = Arc::new(Monitor {
        buckets_measurement: parking_lot::RwLock::new(HashMap::new()),
        buckets_throttle: parking_lot::RwLock::new(HashMap::new()),
        bucket_moving_avg_ticker: parking_lot::Mutex::new(Some(tokio::time::interval(Duration::from_secs(2)))),
        ctx,
        node_count: num_nodes,
    });
    let m2 = monitor.clone();
    spawn_supervised("bandwidth moving average", monitor.ctx.clone(), move || {
        let m2 = m2.clone();
        async move { m2.track_ewma().await }
    });
    monitor
}

impl Monitor {
    pub(crate) fn update_measurement(&self, options: &BucketOptions, bytes: u64) {
        let mut mlock = self.buckets_measurement.write();

        let tm = mlock.get(options).cloned().unwrap_or_else(|| Arc::new(BucketMeasurement::default()));
        tm.increment_bytes(bytes);
        mlock.insert(options.clone(), tm);
    }
}

/// SelectionFunction for buckets
pub(crate) type SelectionFunction = Box<dyn Fn(&str) -> bool + Send + Sync>;

/// SelectBuckets will select all the buckets passed in.
pub fn select_buckets(buckets: Vec<String>) -> SelectionFunction {
    if buckets.len() == 0 {
        return Box::new(|_bucket: &str| true);
    }
    Box::new(move |bucket: &str| buckets.iter().any(|bucket_name| bucket_name == bucket))
}

/// Details for the measured bandwidth
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Details {
    #[serde(rename = "limitInBits")]
    pub limit_in_bytes_per_second: i64,
    #[serde(rename = "currentBandwidth")]
    pub current_bandwidth_in_bytes_per_second: f64,
}

/// BucketBandwidthReport captures the details for all buckets.
// TODO(port): JSON map keyed by struct (BucketOptions) is not valid serde_json; needs custom key encoding
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BucketBandwidthReport {
    #[serde(rename = "bucketStats", default, skip_serializing_if = "HashMap::is_empty")]
    pub bucket_stats: HashMap<BucketOptions, Details>,
}

impl Monitor {
    /// GetReport gets the report for all bucket bandwidth details.
    pub fn get_report(&self, select_bucket: &SelectionFunction) -> BucketBandwidthReport {
        // mlock.RLock is taken inside getReport (lock folded into the map)
        self.build_report(select_bucket)
    }

    pub(crate) fn build_report(&self, select_bucket: &SelectionFunction) -> BucketBandwidthReport {
        let mut report = BucketBandwidthReport { bucket_stats: HashMap::new() };
        let mlock = self.buckets_measurement.read();
        for (bucket_opts, bucket_measurement) in mlock.iter() {
            if !select_bucket(&bucket_opts.name) {
                continue;
            }
            let tlock = self.buckets_throttle.read();
            if let Some(tgt_throttle) = tlock.get(bucket_opts) {
                let curr_bw = bucket_measurement.get_exp_moving_avg_bytes_per_second();
                report.bucket_stats.insert(
                    bucket_opts.clone(),
                    Details {
                        limit_in_bytes_per_second: tgt_throttle.read().node_bandwidth_per_sec * (self.node_count as i64),
                        current_bandwidth_in_bytes_per_second: curr_bw,
                    },
                );
            }
        }
        report
    }

    pub async fn track_ewma(&self) {
        // A restart after a panic finds the ticker taken: start a fresh one.
        let taken = self.bucket_moving_avg_ticker.lock().take();
        let mut ticker = taken.unwrap_or_else(|| tokio::time::interval(Duration::from_secs(2)));
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    self.update_moving_avg();
                }
                _ = self.ctx.cancelled() => {
                    return;
                }
            }
        }
    }

    pub fn update_moving_avg(&self) {
        let mlock = self.buckets_measurement.write();
        for (_, bucket_measurement) in mlock.iter() {
            bucket_measurement.update_exponential_moving_average(Instant::now());
        }
    }

    pub fn init(&self, options: &BucketOptions) {
        let mut mlock = self.buckets_measurement.write();

        if !mlock.contains_key(options) {
            mlock.insert(options.clone(), Arc::new(new_bucket_measurement(Instant::now())));
        }
    }

    /// DeleteBucket deletes monitoring the 'bucket'
    pub fn delete_bucket(&self, bucket: &str) {
        {
            let mut tlock = self.buckets_throttle.write();
            tlock.retain(|options, _| !(options.name == bucket));
        }

        {
            let mut mlock = self.buckets_measurement.write();
            mlock.retain(|options, _| !(options.name == bucket));
        }
    }

    /// DeleteBucketThrottle deletes monitoring for a bucket's target
    pub fn delete_bucket_throttle(&self, bucket: &str, arn: &str) {
        let key = BucketOptions { name: bucket.to_string(), replication_arn: arn.to_string() };
        self.buckets_throttle.write().remove(&key);
        self.buckets_measurement.write().remove(&key);
    }

    /// throttle returns currently configured throttle for this bucket
    pub fn throttle(&self, options: &BucketOptions) -> Option<Arc<parking_lot::RwLock<BucketThrottle>>> {
        let tlock = self.buckets_throttle.read();
        tlock.get(options).cloned()
    }

    /// SetBandwidthLimit sets the bandwidth limit for a bucket
    pub fn set_bandwidth_limit(&self, bucket: &str, arn: &str, limit: i64) {
        let mut tlock = self.buckets_throttle.write();
        let limit_bytes = limit / (self.node_count as i64);
        let key = BucketOptions { name: bucket.to_string(), replication_arn: arn.to_string() };
        let limiter = Arc::new(rate::new_limiter(limit_bytes as f64, limit_bytes));
        match tlock.get(&key) {
            // readers in flight hold this throttle: the new limit applies to them too
            Some(throttle) => {
                let mut limits = throttle.write();
                limits.node_bandwidth_per_sec = limit_bytes;
                limits.limiter = limiter;
            }
            None => {
                tlock.insert(key, Arc::new(parking_lot::RwLock::new(BucketThrottle { limiter, node_bandwidth_per_sec: limit_bytes })));
            }
        }
    }

    /// IsThrottled returns true if a bucket has bandwidth throttling enabled.
    pub fn is_throttled(&self, bucket: &str, arn: &str) -> bool {
        let tlock = self.buckets_throttle.read();
        tlock.contains_key(&BucketOptions { name: bucket.to_string(), replication_arn: arn.to_string() })
    }
}

#[cfg(test)]
#[path = "monitor_tests.rs"]
mod tests;
