use crate::reloc::replication::target_replication::ser_go_float;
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

// QStat holds queue stats for replication
#[derive(Default, Clone, Copy, Serialize, Deserialize)]
pub struct QStat {
    #[serde(rename = "count", serialize_with = "ser_go_float")]
    pub count: f64,
    #[serde(rename = "bytes", serialize_with = "ser_go_float")]
    pub bytes: f64,
}

impl QStat {
pub fn add(&self, other: QStat) -> QStat {
        QStat { bytes: self.bytes + other.bytes, count: self.count + other.count }
    }
}
