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
use crate::reloc::usage_cache::size_histogram_v1::SizeHistogramV1;
use crate::reloc::usage_cache::data_usage_hash_map::DataUsageHashMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageEntryV7")]
pub(crate) struct DataUsageEntryV7 {
    #[serde(rename = "ch", default)]
    pub children: DataUsageHashMap,
    // These fields do no include any children.
    #[serde(rename = "sz", default)]
    pub size: i64,
    #[serde(rename = "os", default)]
    pub objects: u64,
    #[serde(rename = "vs", default)]
    pub versions: u64, // Versions that are not delete markers.
    // The delete markers, the versions histogram and the tier statistics of version 7 are not migrated: the scanner
    // counts them again in its next cycle.
    #[serde(rename = "szs", default)]
    pub obj_sizes: SizeHistogramV1,
    #[serde(rename = "c", default)]
    pub compacted: bool,
}
