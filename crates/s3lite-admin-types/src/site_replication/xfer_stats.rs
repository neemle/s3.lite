use crate::ser_wire_float;
use serde::{Deserialize, Serialize};

/// XferStats holds transfer rate info for uploads/sec
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct XferStats {
    #[serde(rename = "avgRate", serialize_with = "ser_wire_float")]
    pub avg_rate: f64,
    #[serde(rename = "peakRate", serialize_with = "ser_wire_float")]
    pub peak_rate: f64,
    #[serde(rename = "currRate", serialize_with = "ser_wire_float")]
    pub curr_rate: f64,
}
