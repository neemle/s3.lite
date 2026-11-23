use serde::{Deserialize, Serialize};

// tierStats holds per-tier stats of a remote tier.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "tierStats")]
pub struct TierStats {
    #[serde(rename = "ts", alias = "TotalSize", default)]
    pub total_size: u64,
    #[serde(rename = "nv", alias = "NumVersions", default)]
    pub num_versions: i64,
    #[serde(rename = "no", alias = "NumObjects", default)]
    pub num_objects: i64,
}

impl TierStats {
pub fn add(&self, other: TierStats) -> TierStats {
        TierStats {
            total_size: self.total_size + other.total_size,
            num_versions: self.num_versions + other.num_versions,
            num_objects: self.num_objects + other.num_objects,
        }
    }
}
