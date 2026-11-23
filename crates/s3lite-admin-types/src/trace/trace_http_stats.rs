use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::internal::pubsub::Maskable;
use crate::trace::trace_call_stats::TraceCallStats;
use crate::trace::trace_request_info::TraceRequestInfo;
use crate::trace::trace_response_info::TraceResponseInfo;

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
