use crate::reloc::replication::timed::*;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use std::sync::atomic::{AtomicU64, Ordering};
use parking_lot::Mutex;
use regex::Regex;
use s3lite_kernel::domain::kernel::units;
use s3lite_bucket_rules::domain::bucket_rules::replication;
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use crate::reloc::replication::running_stat::RunningStat;

// ActiveWorkerStat is stat for active replication workers
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct ActiveWorkerStat {
    #[serde(rename = "curr")]
    pub curr: i32,
    #[serde(rename = "avg")]
    pub avg: f32,
    #[serde(rename = "max")]
    pub max: i32,
    #[serde(skip)]
    pub hist: RunningStat,
}

impl ActiveWorkerStat {
// update curr and max workers; `curr` is the number of active workers of the replication pool (0 when there is no pool yet).
    pub fn update_from(&mut self, curr: i32) {
        let active_worker_stat = self;
        active_worker_stat.curr = curr;
        active_worker_stat.hist.update(active_worker_stat.curr as f64);
        active_worker_stat.avg = active_worker_stat.hist.mean() as f32;
        active_worker_stat.max = active_worker_stat.hist.max() as i32;
    }

pub fn get(&self) -> ActiveWorkerStat {
        let active_worker_stat = self;
        
        ActiveWorkerStat {
            curr: active_worker_stat.curr,
            avg: active_worker_stat.avg,
            max: active_worker_stat.max,
            ..Default::default()
        }
    }
}
