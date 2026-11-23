use serde::{Deserialize, Serialize};
use crate::reloc::usage_cache::SizeHistogram;
use crate::reloc::usage_cache::DataUsageHashMap;

//msgp:tuple dataUsageEntryV3
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageEntryV3")]
pub(crate) struct DataUsageEntryV3 {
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
