use serde::{Deserialize, Serialize};
use crate::reloc::usage_cache::SizeHistogram;
use crate::reloc::usage_cache::DataUsageHashMap;

//msgp:tuple dataUsageEntryV5
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageEntryV5")]
pub(crate) struct DataUsageEntryV5 {
    #[serde(rename = "Children")]
    pub children: DataUsageHashMap,
    // These fields do no include any children.
    #[serde(rename = "Size")]
    pub size: i64,
    #[serde(rename = "Objects")]
    pub objects: u64,
    #[serde(rename = "Versions")]
    pub versions: u64, // Versions that are not delete markers.
    #[serde(rename = "ObjSizes")]
    pub obj_sizes: SizeHistogram,
    #[serde(rename = "Compacted")]
    pub compacted: bool,
}
