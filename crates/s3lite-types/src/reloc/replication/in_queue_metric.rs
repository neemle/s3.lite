use serde::{Deserialize, Serialize};
use crate::reloc::replication::QStat;

// InQueueMetric holds queue stats for replication
// TODO(port): msgp short names (cq/aq/pq) are accepted as aliases only
#[derive(Default, Clone, Copy, Serialize, Deserialize)]
pub struct InQueueMetric {
    #[serde(rename = "curr", alias = "cq")]
    pub curr: QStat,
    #[serde(rename = "avg", alias = "aq")]
    pub avg: QStat,
    #[serde(rename = "max", alias = "pq")]
    pub max: QStat,
}

impl InQueueMetric {
pub fn merge(&self, other: InQueueMetric) -> InQueueMetric {
        let qm = self;
        InQueueMetric {
            curr: qm.curr.add(other.curr),
            avg: qm.avg.add(other.avg),
            max: qm.max.add(other.max),
        }
    }
}
