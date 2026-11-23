use std::collections::HashMap;
use serde::{Deserialize, Serialize};
use crate::reloc::usage_cache::DataUsageEntryV4;
use crate::reloc::usage_cache::DataUsageCacheInfo;

// dataUsageCacheV4 contains a cache of data usage entries version 4.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageCacheV4")]
pub(crate) struct DataUsageCacheV4 {
    #[serde(rename = "Info")]
    pub info: DataUsageCacheInfo,
    #[serde(rename = "Cache")]
    pub cache: HashMap<String, DataUsageEntryV4>,
}
