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

/// ResyncTargetDecision is struct that represents resync decision for this target
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ResyncTargetDecision {
    #[serde(rename = "Replicate")]
    pub replicate: bool,
    #[serde(rename = "ResetID")]
    pub reset_id: String,
    #[serde(rename = "ResetBeforeDate")]
    pub reset_before_date: Timestamp,
}
