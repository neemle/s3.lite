use std::collections::HashMap;
use serde::{Deserialize, Serialize};
use crate::prelude::Result;
use crate::reloc::usage_cache::DataUsageEntry;
use crate::reloc::usage_cache::DataUsageEntryV6;
use crate::reloc::usage_cache::DataUsageCache;
use crate::reloc::usage_cache::DataUsageCacheInfo;
use crate::reloc::usage_cache::legacy_usage_cache::LegacyUsageCache;

// dataUsageCacheV6 contains a cache of data usage entries version 6.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageCacheV6")]
pub(crate) struct DataUsageCacheV6 {
    #[serde(rename = "Info")]
    pub info: DataUsageCacheInfo,
    #[serde(rename = "Cache")]
    pub cache: HashMap<String, DataUsageEntryV6>,
}

impl LegacyUsageCache for DataUsageCacheV6 {
    fn decode(&mut self, raw: &[u8]) -> Result<()> {
        self.unmarshal_msg(raw)?;
        Ok(())
    }

    fn upgrade(&self, destination: &mut DataUsageCache) {
        destination.info = self.info.clone();
        destination.cache = HashMap::with_capacity(self.cache.len());
        for (k, value) in self.cache.iter() {
            let due = DataUsageEntry {
                children: value.children.clone(),
                size: value.size,
                objects: value.objects,
                versions: value.versions,
                obj_sizes: value.obj_sizes.clone(),
                compacted: value.compacted,
                ..Default::default()
            };
            destination.cache.insert(k.clone(), due);
        }
    }
}
