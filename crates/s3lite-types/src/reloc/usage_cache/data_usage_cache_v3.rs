use std::collections::HashMap;
use serde::{Deserialize, Serialize};
use crate::reloc::usage_cache::DataUsageEntryV3;
use crate::reloc::usage_cache::DataUsageCacheInfo;

// dataUsageCacheV3 contains a cache of data usage entries version 3.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageCacheV3")]
pub(crate) struct DataUsageCacheV3 {
    #[serde(rename = "Info")]
    pub info: DataUsageCacheInfo,
    #[serde(rename = "Cache")]
    pub cache: HashMap<String, DataUsageEntryV3>,
}
