use crate::trace::go_duration::go_duration;
use crate::trace::sorted_map::sorted_map;
use crate::info::is_zero_i64;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::internal::pubsub::Maskable;
use crate::trace::trace_type::TraceType;
use crate::trace::trace_http_stats::TraceHTTPStats;

// TraceInfo - represents a trace record, additionally
// also reports errors if any while listening on trace.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TraceInfo {
    #[serde(rename = "type", default)]
    pub trace_type: TraceType,

    #[serde(rename = "nodename", default)]
    pub node_name: String,
    #[serde(rename = "funcname", default)]
    pub func_name: String,
    #[serde(rename = "time", default)]
    pub time: Timestamp,
    #[serde(rename = "path", default)]
    pub path: String,
    #[serde(rename = "dur", default, with = "go_duration")]
    pub duration: std::time::Duration,

    #[serde(rename = "bytes", default, skip_serializing_if = "is_zero_i64")]
    pub bytes: i64,
    #[serde(rename = "msg", default, skip_serializing_if = "String::is_empty")]
    pub message: String,
    #[serde(rename = "error", default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    #[serde(rename = "custom", default, skip_serializing_if = "HashMap::is_empty", with = "sorted_map")]
    pub custom: HashMap<String, String>,

    #[serde(rename = "http", default, skip_serializing_if = "Option::is_none")]
    pub http: Option<TraceHTTPStats>,
    #[serde(rename = "healResult", default, skip_serializing_if = "Option::is_none")]
    pub heal_result: Option<super::super::HealResultItem>,
}

impl Maskable for TraceInfo {
    // Mask returns the trace type as a mask.
    fn mask(&self) -> u64 {
        self.trace_type.mask()
    }
}

impl TraceInfo {
// Mask returns the trace type as a mask.
    pub fn mask(&self) -> u64 {
        self.trace_type.mask()
    }
}
