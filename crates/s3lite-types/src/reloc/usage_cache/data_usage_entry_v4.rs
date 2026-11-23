use serde::{Deserialize, Serialize};
use crate::reloc::usage_cache::SizeHistogram;
use crate::reloc::usage_cache::DataUsageHashMap;

//msgp:tuple dataUsageEntryV4
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageEntryV4")]
pub struct DataUsageEntryV4 {
    #[serde(rename = "Children")]
    pub children: DataUsageHashMap,
    // These fields do no include any children.
    #[serde(rename = "Size")]
    pub size: i64,
    #[serde(rename = "Objects")]
    pub objects: u64,
    #[serde(rename = "ObjSizes")]
    pub obj_sizes: SizeHistogram,
}
