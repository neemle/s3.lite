use serde::{Deserialize, Serialize};
use crate::reloc::usage_cache::SizeHistogram;
use crate::reloc::usage_cache::DataUsageHashMap;

//msgp:encode ignore dataUsageEntryV2 dataUsageEntryV3 dataUsageEntryV4 dataUsageEntryV5 dataUsageEntryV6 dataUsageEntryV7
//msgp:marshal ignore dataUsageEntryV2 dataUsageEntryV3 dataUsageEntryV4 dataUsageEntryV5 dataUsageEntryV6 dataUsageEntryV7

//msgp:tuple dataUsageEntryV2
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageEntryV2")]
pub struct DataUsageEntryV2 {
    // These fields do no include any children.
    #[serde(rename = "Size")]
    pub size: i64,
    #[serde(rename = "Objects")]
    pub objects: u64,
    #[serde(rename = "ObjSizes")]
    pub obj_sizes: SizeHistogram,
    #[serde(rename = "Children")]
    pub children: DataUsageHashMap,
}
