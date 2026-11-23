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
use crate::reloc::usage_cache::data_usage_entry::DataUsageEntry;
use crate::reloc::usage_cache::data_usage_entry_v7::DataUsageEntryV7;
use crate::reloc::usage_cache::data_usage_cache::DataUsageCache;
use crate::reloc::usage_cache::data_usage_cache_info::DataUsageCacheInfo;
use crate::reloc::usage_cache::legacy_usage_cache::LegacyUsageCache;

// dataUsageCacheV7 contains a cache of data usage entries version 7.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageCacheV7")]
pub struct DataUsageCacheV7 {
    #[serde(rename = "Info")]
    pub info: DataUsageCacheInfo,
    #[serde(rename = "Cache")]
    pub(crate) cache: HashMap<String, DataUsageEntryV7>,
}

impl LegacyUsageCache for DataUsageCacheV7 {
    fn decode(&mut self, raw: &[u8]) -> Result<()> {
        self.unmarshal_msg(raw)?;
        Ok(())
    }

    fn upgrade(&self, destination: &mut DataUsageCache) {
        destination.info = self.info.clone();
        destination.cache = HashMap::with_capacity(self.cache.len());
        for (k, value) in self.cache.iter() {
            let mut sz_hist = SizeHistogram::default();
            sz_hist.merge_v1(&value.obj_sizes);
            destination.cache.insert(
                k.clone(),
                DataUsageEntry {
                    children: value.children.clone(),
                    size: value.size,
                    objects: value.objects,
                    versions: value.versions,
                    obj_sizes: sz_hist,
                    compacted: value.compacted,
                    ..Default::default()
                },
            );
        }
    }
}
