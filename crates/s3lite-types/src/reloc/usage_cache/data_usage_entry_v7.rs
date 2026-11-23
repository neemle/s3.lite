use serde::{Deserialize, Serialize};
use crate::reloc::usage_cache::SizeHistogramV1;
use crate::reloc::usage_cache::DataUsageHashMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageEntryV7")]
pub(crate) struct DataUsageEntryV7 {
    #[serde(rename = "ch", default)]
    pub children: DataUsageHashMap,
    // These fields do no include any children.
    #[serde(rename = "sz", default)]
    pub size: i64,
    #[serde(rename = "os", default)]
    pub objects: u64,
    #[serde(rename = "vs", default)]
    pub versions: u64, // Versions that are not delete markers.
    // The delete markers, the versions histogram and the tier statistics of version 7 are not migrated: the scanner
    // counts them again in its next cycle.
    #[serde(rename = "szs", default)]
    pub obj_sizes: SizeHistogramV1,
    #[serde(rename = "c", default)]
    pub compacted: bool,
}
