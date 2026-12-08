use crate::trace::nanos_duration;
use serde::{Deserialize, Serialize};

// TraceCallStats records request stats
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TraceCallStats {
    #[serde(rename = "inputbytes", default)]
    pub input_bytes: isize,
    #[serde(rename = "outputbytes", default)]
    pub output_bytes: isize,
    #[serde(rename = "latency", default, with = "nanos_duration")]
    pub latency: std::time::Duration,
    #[serde(rename = "timetofirstbyte", default, with = "nanos_duration")]
    pub time_to_first_byte: std::time::Duration,
}
