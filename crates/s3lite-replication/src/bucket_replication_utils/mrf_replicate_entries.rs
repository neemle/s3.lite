use crate::prelude::*;
use crate::bucket_replication_utils::mrf_replicate_entry::MRFReplicateEntry;

/// MRFReplicateEntries has the map of MRF entries to save to disk
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MRFReplicateEntries {
    #[serde(rename = "entries", alias = "e")]
    pub entries: HashMap<String, MRFReplicateEntry>,
    #[serde(rename = "version", alias = "v")]
    pub version: i32,
}
