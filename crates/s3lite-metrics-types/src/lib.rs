//! s3lite-metrics-types (rank R5): the vocabulary of metrics collection (DOS-106, DOS-92).
//!
//! Metric descriptors and groups, the HTTP and connection statistics values, the scanner and tier statistics values and the
//! resource metric constants: the types the process state holds and the notification port names. The code that reads the process
//! state to fill them (the collectors) lives in `s3lite-metrics`.
#![warn(unused_must_use)]
#![recursion_limit = "256"]

/// The namespace the moved files name their siblings in (`crate::cmd::X`).
mod cmd {
    pub use crate::*;
}

/// The `internal` namespace of the moved files, from the crates below.
mod internal {
    
    pub use s3lite_bucket_rules::internal::event;
    
    pub use s3lite_crypto::internal::crypto;
    pub use s3lite_crypto::internal::kms;
    
    
    pub use s3lite_http::internal::http;
    pub use s3lite_logger::internal::logger;
    
    
    
}

mod prelude;
use s3lite_msgp as msgp;
use s3lite_host_ports::{HostPorts, HubAny};
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_state::Svc;
use s3lite_types::cmd::BucketUsageInfo;
use s3lite_types::cmd::{ObjectExistsAsDirectory, ObjectInfo};
use s3lite_admin_types as admin_types;

mod http_stats_part_01_conn_stats;
pub use http_stats_part_01_conn_stats::*;
mod http_stats_part_02_impl_http_stats;
pub use http_stats_part_02_impl_http_stats::*;
mod metrics_part_01_http_requests_duration;
pub use metrics_part_01_http_requests_duration::*;
mod metrics_realtime;
pub use metrics_realtime::*;
mod metrics_v2_gen;
pub use metrics_v2_gen::*;
mod metrics_v2_part_01_node_collector;
pub use metrics_v2_part_01_node_collector::*;
mod metrics_v2_part_06_get_srv_proc_metrics;
pub use metrics_v2_part_06_get_srv_proc_metrics::*;
mod metrics_v3_cache;
pub use metrics_v3_cache::*;
mod metrics_v3_system_drive;
pub use metrics_v3_system_drive::*;
mod metrics_v3_types_part_01_collector_path;
pub use metrics_v3_types_part_01_collector_path::*;
mod metrics_v3_types_part_02_new_metrics_group;
pub use metrics_v3_types_part_02_new_metrics_group::*;
mod tier_last_day_stats;
pub use tier_last_day_stats::*;
mod tier_last_day_stats_gen;
pub use tier_last_day_stats_gen::*;
pub mod server_http_stats;
pub use server_http_stats::*;
mod metrics_group_v2;
pub use metrics_group_v2::*;

// Grid payload codecs of the metric values (the transport crate owns `RoundTripper` but must not name these types).
s3lite_grid::impl_round_tripper_msgp!(MetricV2, DailyAllTierStats);
