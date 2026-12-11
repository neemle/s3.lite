//! Trace types of the management API (TraceType bitmask, TraceInfo and friends).

#![warn(unused_must_use)]

pub mod nanos_duration;
pub(crate) mod base64_bytes;
pub(crate) mod header_lists;
pub(crate) mod sorted_map;
mod trace_type;
mod constants;
mod trace_info;
mod zero_i64;
mod trace_http_stats;
mod trace_call_stats;
mod trace_request_info;
mod trace_response_info;
mod service_trace_opts;

pub use trace_type::TraceType;
pub use constants::{
    TRACE_ALL, TRACE_BATCH, TRACE_BATCH_EXPIRE, TRACE_BATCH_KEY_ROTATION, TRACE_BATCH_REPLICATION,
    TRACE_BOOTSTRAP, TRACE_DECOMMISSION, TRACE_HEALING, TRACE_ILM, TRACE_INTERNAL, TRACE_KMS,
    TRACE_OS, TRACE_REBALANCE, TRACE_REPLICATION_RESYNC, TRACE_S3, TRACE_SCANNER, TRACE_STORAGE,
};
pub use trace_info::TraceInfo;
pub use trace_http_stats::TraceHTTPStats;
pub use trace_call_stats::TraceCallStats;
pub use trace_request_info::TraceRequestInfo;
pub use trace_response_info::TraceResponseInfo;
pub use service_trace_opts::ServiceTraceOpts;
