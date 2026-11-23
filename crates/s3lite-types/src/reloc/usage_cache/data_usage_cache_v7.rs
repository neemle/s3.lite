use std::collections::HashMap;
use serde::{Deserialize, Serialize};
use crate::prelude::Result;
use crate::reloc::usage_cache::SizeHistogram;
use crate::reloc::usage_cache::DataUsageEntry;
use crate::reloc::usage_cache::DataUsageEntryV7;
use crate::reloc::usage_cache::DataUsageCache;
use crate::reloc::usage_cache::DataUsageCacheInfo;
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
