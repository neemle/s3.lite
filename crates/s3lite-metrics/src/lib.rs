//! s3lite-metrics: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace.
use s3lite_ports::hubs::iam::*;
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_ports::cmd::*;
use s3lite_xl_storage::cmd::*;
use s3lite_rpc_client::cmd::*;
use s3lite_etcd::cmd::*;
use s3lite_types::reloc::{
    api_errors::*, hostnet::*, layout::*, locking::*, misc::*, reserved::*, usage::*,
};
use s3lite_kernel::domain::kernel::hostaddr::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_service_core::domain::kernel::dynamic_timeouts::*;
pub use s3lite_service_core::cmd::*;
pub use s3lite_service_core::{admin_types, domain, envs, internal, pkg, ports, s3_client, sio, kes_client};
pub use s3lite_grid::{impl_round_tripper_inherent, impl_round_tripper_msgp, impl_round_tripper_serde};
pub(crate) mod prelude {
    
}
/// The old `crate::cmd::...` paths of the moved stems.
pub(crate) mod cmd {
    pub use super::*;
}


mod metrics_v2_gen;
pub use metrics_v2_gen::*;
#[cfg(test)]
mod metric_name_tests;
#[cfg(test)]
mod metrics_object_layer_tests;
mod metrics_v3;
pub use metrics_v3::*;
mod metrics_v3_api;
pub(crate) use metrics_v3_api::*;
mod metrics_v3_audit;
pub(crate) use metrics_v3_audit::*;
mod metrics_v3_bucket_replication;
pub(crate) use metrics_v3_bucket_replication::*;
mod metrics_v3_cluster_config;
pub(crate) use metrics_v3_cluster_config::*;
mod metrics_v3_cluster_erasure_set;
pub(crate) use metrics_v3_cluster_erasure_set::*;
mod metrics_v3_cluster_health;
pub(crate) use metrics_v3_cluster_health::*;
mod metrics_v3_cluster_iam;
pub(crate) use metrics_v3_cluster_iam::*;
mod metrics_v3_cluster_notification;
pub(crate) use metrics_v3_cluster_notification::*;
mod metrics_v3_cluster_usage;
pub(crate) use metrics_v3_cluster_usage::*;
mod metrics_v3_replication;
pub(crate) use metrics_v3_replication::*;
mod metrics_v3_scanner;
pub(crate) use metrics_v3_scanner::*;
mod metrics_v3_system_cpu;
pub(crate) use metrics_v3_system_cpu::*;
mod metrics_v3_system_memory;
pub(crate) use metrics_v3_system_memory::*;
mod metrics_v3_system_network;
pub(crate) use metrics_v3_system_network::*;
mod metrics_v3_system_process;
pub(crate) use metrics_v3_system_process::*;
#[cfg(test)]
mod perf_tests;
mod speedtest;
pub use speedtest::*;

pub(crate) mod lowered;
pub use lowered::*;
pub mod metrics;
pub use metrics::*;
pub mod metrics_realtime;
pub use metrics_realtime::*;
pub mod metrics_resource;
pub use metrics_resource::*;
pub mod metrics_v2;
pub use metrics_v2::*;
pub mod metrics_v3_cache;
pub use metrics_v3_cache::*;
pub mod metrics_v3_types;
pub use metrics_v3_types::*;
pub mod lowered_metrics;
pub use lowered_metrics::*;
pub mod http_stats;
pub mod metrics_v3_ilm;
pub use metrics_v3_ilm::*;
pub mod metrics_v3_logger_webhook;
pub use metrics_v3_logger_webhook::*;
pub mod metrics_v3_system_drive;
pub use metrics_v3_system_drive::*;
#[cfg(test)]
mod vendor_idents_tests;
