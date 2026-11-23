use std::collections::HashMap;
use serde::{Deserialize, Serialize};
use crate::reloc::usage_cache::DataUsageEntryV5;
use crate::reloc::usage_cache::DataUsageCacheInfo;

// dataUsageCacheV5 contains a cache of data usage entries version 5.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageCacheV5")]
pub(crate) struct DataUsageCacheV5 {
    #[serde(rename = "Info")]
    pub info: DataUsageCacheInfo,
    #[serde(rename = "Cache")]
    pub cache: HashMap<String, DataUsageEntryV5>,
}
