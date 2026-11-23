use s3lite_msgp as msgp;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use crate::reloc::usage_cache::{admin_types, msgp};
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_kernel::domain::kernel::{pathx, units};
use std::collections::{HashMap, HashSet};
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::mpsc;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use anyhow::anyhow;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::prelude::Result;
use std::io::{Read, Write};

// tierStats holds per-tier stats of a remote tier.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "tierStats")]
pub struct TierStats {
    #[serde(rename = "ts", alias = "TotalSize", default)]
    pub total_size: u64,
    #[serde(rename = "nv", alias = "NumVersions", default)]
    pub num_versions: i64,
    #[serde(rename = "no", alias = "NumObjects", default)]
    pub num_objects: i64,
}

impl TierStats {
pub fn add(&self, other: TierStats) -> TierStats {
        TierStats {
            total_size: self.total_size + other.total_size,
            num_versions: self.num_versions + other.num_versions,
            num_objects: self.num_objects + other.num_objects,
        }
    }
}
