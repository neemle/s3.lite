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
use crate::reloc::replication::resync_target_decision::ResyncTargetDecision;

/// ResyncDecision is a struct representing a map with target's individual resync decisions
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ResyncDecision {
    pub targets: Option<HashMap<String, ResyncTargetDecision>>, // None == nil map
}

impl ResyncDecision {
/// Empty returns true if no targets with resync decision present
    pub fn empty(&self) -> bool {
        self.targets.is_none()
    }

pub fn must_resync(&self) -> bool {
        self.targets.as_ref().is_some_and(|targets| targets.values().any(|target| target.replicate))
    }

pub fn must_resync_target(&self, tgt_arn: &str) -> bool {
        let Some(targets) = &self.targets else {
            return false;
        };
        let target = targets.get(tgt_arn);
        target.is_some_and(|target| target.replicate)
    }
}
