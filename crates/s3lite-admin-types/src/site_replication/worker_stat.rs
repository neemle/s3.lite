use crate::ser_wire_float32;
use serde::{Deserialize, Serialize};

/// WorkerStat has stats on number of replication workers
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkerStat {
    #[serde(rename = "curr")]
    pub curr: i32,
    #[serde(rename = "avg", serialize_with = "ser_wire_float32")]
    pub avg: f32,
    #[serde(rename = "max")]
    pub max: i32,
}
