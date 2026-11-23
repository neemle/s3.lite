use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::internal::pubsub::Maskable;
use crate::trace::TraceCallStats;
use crate::trace::TraceRequestInfo;
use crate::trace::TraceResponseInfo;

// TraceHTTPStats holds statistics for HTTP requests.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TraceHTTPStats {
    #[serde(rename = "request", default)]
    pub req_info: TraceRequestInfo,
    #[serde(rename = "response", default)]
    pub resp_info: TraceResponseInfo,
    #[serde(rename = "stats", default)]
    pub call_stats: TraceCallStats,
}
