use serde::{Deserialize, Serialize};

/// DowntimeStat - replication.Stat: the aggregates of a downtime series
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DowntimeStat {
    #[serde(rename = "total")]
    pub total: i64,
    #[serde(rename = "avg")]
    pub avg: i64,
    #[serde(rename = "max")]
    pub max: i64,
}
