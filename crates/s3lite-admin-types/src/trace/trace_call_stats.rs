use crate::trace::go_duration::go_duration;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::internal::pubsub::Maskable;

// TraceCallStats records request stats
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TraceCallStats {
    #[serde(rename = "inputbytes", default)]
    pub input_bytes: isize,
    #[serde(rename = "outputbytes", default)]
    pub output_bytes: isize,
    #[serde(rename = "latency", default, with = "go_duration")]
    pub latency: std::time::Duration,
    #[serde(rename = "timetofirstbyte", default, with = "go_duration")]
    pub time_to_first_byte: std::time::Duration,
}
