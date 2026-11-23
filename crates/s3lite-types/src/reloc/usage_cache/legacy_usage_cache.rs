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
use crate::reloc::usage_cache::data_usage_cache::DataUsageCache;

// LegacyUsageCache - a cache file layout of an older version (decode only), migrated to the current dataUsageCache.
pub(super) trait LegacyUsageCache: Default {
    fn decode(&mut self, raw: &[u8]) -> Result<()>;
    // upgrade replaces `d.Info` and `d.Cache` with the migrated content.
    fn upgrade(&self, destination: &mut DataUsageCache);
}
