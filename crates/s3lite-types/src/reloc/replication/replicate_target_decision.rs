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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "replicateTargetDecision")]
pub struct ReplicateTargetDecision {
    #[serde(rename = "Replicate")]
    pub replicate: bool,     // Replicate to this target
    #[serde(rename = "Synchronous")]
    pub synchronous: bool,   // Synchronous replication configured.
    #[serde(rename = "Arn")]
    pub arn: String,         // ARN of replication target
    #[serde(rename = "ID")]
    pub id: String,
}

impl ReplicateTargetDecision {
pub fn string(&self) -> String {
        format!("{};{};{};{}", self.replicate, self.synchronous, self.arn, self.id)
    }
}
