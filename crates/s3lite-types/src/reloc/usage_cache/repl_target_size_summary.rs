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

// replTargetSizeSummary holds summary of replication stats by target
#[derive(Debug, Clone, Default)]
pub struct ReplTargetSizeSummary {
    pub replicated_size: i64,
    pub replicated_count: i64,
    pub pending_size: i64,
    pub failed_size: i64,
    pub pending_count: u64,
    pub failed_count: u64,
}
