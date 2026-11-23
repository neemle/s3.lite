use serde::{Deserialize, Serialize};
use crate::site_replication::DowntimeStat;

/// DowntimeInfo - replication.DowntimeInfo: the link information of a peer
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DowntimeInfo {
    #[serde(rename = "duration")]
    pub duration: DowntimeStat,
    #[serde(rename = "count")]
    pub count: DowntimeStat,
}
