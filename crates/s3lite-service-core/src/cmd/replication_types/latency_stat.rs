use crate::cmd::*;
use crate::prelude::*;
use crate::s3_client as s3c;
use parking_lot::RwLock as PLRwLock;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::http as xhttp;
use crate::{admin_types, s3_client};
use crate::internal::{amztime, auth, crypto, hash, kms, logger};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::LazyLock;
use futures::future::BoxFuture;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::atomic::AtomicI64;
use parking_lot::RwLock;
use crate::internal::bucket::{lifecycle, replication, versioning};
use crate::internal::config::storageclass;
use crate::s3_client::pkg::{encrypt, tags};
use chrono::{DateTime, Utc};
use crate::admin_types::ProxyMetric;

#[derive(Clone, Default)]
pub struct LatencyStat {
    pub lastmin: LastMinuteLatency,
    pub curr: Duration,
    pub avg: Duration,
    pub peak: Duration,
    pub n: i64,
}

impl LatencyStat {
    pub fn update(&mut self, sample: Duration) {
        self.lastmin.add(sample);
        self.n += 1;
        if sample > self.peak {
            self.peak = sample;
        }
        self.curr = self.lastmin.get_total().avg();
        self.avg = Duration::from_nanos(((self.avg.as_nanos() as i64 * (self.n - 1) + self.curr.as_nanos() as i64) / self.n) as u64);
    }
}

#[cfg(test)]
#[path = "latency_stat_tests.rs"]
mod latency_stat_tests;
