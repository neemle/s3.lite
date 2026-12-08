use crate::ser_wire_float;
use serde::{Deserialize, Serialize};

/// QStat holds count and size for objects in the replication queue
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QStat {
    #[serde(rename = "count", serialize_with = "ser_wire_float")]
    pub count: f64,
    #[serde(rename = "bytes", serialize_with = "ser_wire_float")]
    pub bytes: f64,
}
