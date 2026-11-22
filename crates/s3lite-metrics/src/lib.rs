//! s3lite-metrics: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace (services split).
use s3lite_types::cmd::*;
use s3lite_service_core::cmd::*;

mod metrics_v2_gen;
pub use metrics_v2_gen::*;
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
