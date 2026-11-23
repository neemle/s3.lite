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
use crate::reloc::usage_cache::replication_config::ReplicationConfig;
use crate::reloc::usage_cache::data_usage_entry::DataUsageEntry;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageCacheInfo")]
pub struct DataUsageCacheInfo {
    // Name of the bucket. Also root element.
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "NextCycle")]
    pub next_cycle: u32,
    #[serde(rename = "LastUpdate")]
    pub last_update: Timestamp,
    // indicates if the disk is being healed and scanner
    // should skip healing the disk
    #[serde(rename = "SkipHealing")]
    pub skip_healing: bool,

    // Active lifecycle, if any on the bucket
    #[serde(skip)]
    pub life_cycle: Option<Arc<lifecycle::Lifecycle>>,

    // optional updates channel.
    // If set updates will be sent regularly to this channel.
    // Will not be closed when returned.
    #[serde(skip)]
    pub updates: Option<mpsc::Sender<DataUsageEntry>>,
    #[serde(skip)]
    pub replication: ReplicationConfig,
}
