use std::collections::HashMap;
use serde::{Deserialize, Serialize};
use crate::reloc::usage_cache::DataUsageEntryV2;
use crate::reloc::usage_cache::DataUsageCacheInfo;

//msgp:encode ignore dataUsageCacheV2 dataUsageCacheV3 dataUsageCacheV4 dataUsageCacheV5 dataUsageCacheV6 dataUsageCacheV7
//msgp:marshal ignore dataUsageCacheV2 dataUsageCacheV3 dataUsageCacheV4 dataUsageCacheV5 dataUsageCacheV6 dataUsageCacheV7

// dataUsageCacheV2 contains a cache of data usage entries version 2.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageCacheV2")]
pub struct DataUsageCacheV2 {
    #[serde(rename = "Info")]
    pub info: DataUsageCacheInfo,
    #[serde(rename = "Cache")]
    pub cache: HashMap<String, DataUsageEntryV2>,
}
