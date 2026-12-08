use crate::reloc::replication::target_replication::ser_wire_float;
use serde::{Deserialize, Serialize};

// QStat holds queue stats for replication
#[derive(Default, Clone, Copy, Serialize, Deserialize)]
pub struct QStat {
    #[serde(rename = "count", serialize_with = "ser_wire_float")]
    pub count: f64,
    #[serde(rename = "bytes", serialize_with = "ser_wire_float")]
    pub bytes: f64,
}

impl QStat {
pub fn add(&self, other: QStat) -> QStat {
        QStat { bytes: self.bytes + other.bytes, count: self.count + other.count }
    }
}
