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
use crate::reloc::usage_cache::size_histogram::SizeHistogram;
use crate::reloc::usage_cache::data_usage_hash_map::DataUsageHashMap;

//msgp:tuple dataUsageEntryV6
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageEntryV6")]
pub(crate) struct DataUsageEntryV6 {
    #[serde(rename = "Children")]
    pub children: DataUsageHashMap,
    // These fields do no include any children.
    #[serde(rename = "Size")]
    pub size: i64,
    #[serde(rename = "Objects")]
    pub objects: u64,
    #[serde(rename = "Versions")]
    pub versions: u64, // Versions that are not delete markers.
    #[serde(rename = "ObjSizes")]
    pub obj_sizes: SizeHistogram,
    #[serde(rename = "Compacted")]
    pub compacted: bool,
}
