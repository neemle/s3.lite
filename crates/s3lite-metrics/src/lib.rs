//! s3lite-metrics: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

pub mod consolelogger;
pub use consolelogger::*;
pub mod metrics;
pub use metrics::*;
pub mod metrics_resource;
pub use metrics_resource::*;
pub mod metrics_v2;
pub use metrics_v2::*;
pub mod metrics_v2_gen;
pub use metrics_v2_gen::*;
pub mod metrics_v3;
pub use metrics_v3::*;
pub mod metrics_v3_api;
pub use metrics_v3_api::*;
pub mod metrics_v3_audit;
pub use metrics_v3_audit::*;
pub mod metrics_v3_bucket_replication;
pub use metrics_v3_bucket_replication::*;
pub mod metrics_v3_cluster_config;
pub use metrics_v3_cluster_config::*;
pub mod metrics_v3_cluster_erasure_set;
pub use metrics_v3_cluster_erasure_set::*;
pub mod metrics_v3_cluster_health;
pub use metrics_v3_cluster_health::*;
pub mod metrics_v3_cluster_iam;
pub use metrics_v3_cluster_iam::*;
pub mod metrics_v3_cluster_notification;
pub use metrics_v3_cluster_notification::*;
pub mod metrics_v3_cluster_usage;
pub use metrics_v3_cluster_usage::*;
pub mod metrics_v3_ilm;
pub use metrics_v3_ilm::*;
pub mod metrics_v3_logger_webhook;
pub use metrics_v3_logger_webhook::*;
pub mod metrics_v3_replication;
pub use metrics_v3_replication::*;
pub mod metrics_v3_scanner;
pub use metrics_v3_scanner::*;
pub mod metrics_v3_system_cpu;
pub use metrics_v3_system_cpu::*;
pub mod metrics_v3_system_drive;
pub use metrics_v3_system_drive::*;
pub mod metrics_v3_system_memory;
pub use metrics_v3_system_memory::*;
pub mod metrics_v3_system_network;
pub use metrics_v3_system_network::*;
pub mod metrics_v3_system_process;
pub use metrics_v3_system_process::*;
#[cfg(test)]
mod perf_tests;
pub mod speedtest;
pub use speedtest::*;
