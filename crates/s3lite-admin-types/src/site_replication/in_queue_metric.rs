use serde::{Deserialize, Serialize};
use crate::site_replication::QStat;

/// InQueueMetric holds stats for objects in replication queue
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InQueueMetric {
    #[serde(rename = "curr")]
    pub curr: QStat,
    #[serde(rename = "avg")]
    pub avg: QStat,
    #[serde(rename = "max")]
    pub max: QStat,
}
