//! Layered `cmd` namespace of this crate (technique E3 of the workspace split plan): the Go package `cmd` is one
//! namespace, so the moved stems keep their `use super::*;` and find the names of the lower crates and of the relocated
//! items here, exactly as they found them in the monolith.
#![warn(unused_must_use)]

pub(crate) mod lowered;
pub use lowered::*;
pub use s3lite_ports::hubs::iam::*;
pub mod hub_ports;
pub use hub_ports::*;
// Names of the lower crates (private `use`: visible to the child modules through their `use super::*`, not re-exported).
pub use s3lite_sysio::fsmode::FileMode;
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_ports::cmd::*;
use s3lite_xl_storage::cmd::*;
use s3lite_xl_storage::host::XlStorageHost;
use s3lite_metacache::cmd::*;
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_proto::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_etcd::cmd::*;
use s3lite_types::reloc::{
    api_errors::*, hostnet::*, iam::*, layout::*, locking::*, misc::*,
    replication::*, reserved::*, usage::*, usage_cache::*,
};
use s3lite_kernel::domain::kernel::hostaddr::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_kernel::domain::kernel::objnames::*;
pub use crate::domain::kernel::dynamic_timeouts::*;
pub use crate::domain::types::erasure_errors::*;
pub use crate::domain::types::format_meta::*;
pub use crate::domain::types::hasher::*;
pub use crate::domain::types::last_minute::*;
pub use crate::domain::types::typed_errors::*;
pub use crate::domain::types::batch_job_common_types::*;

pub(crate) mod bootstrap_messages;
pub use bootstrap_messages::*;
pub(crate) mod build_constants;
pub use build_constants::*;
pub(crate) mod config_dir;
pub use config_dir::*;
pub(crate) mod decommetric_string;

pub(crate) mod globals;
pub use globals::*;
pub(crate) mod app_state;
pub use app_state::*;
pub(crate) mod http_tracer;
pub use http_tracer::*;
pub mod iam_support;
pub mod site_replication_types;
pub use site_replication_types::*;
pub mod replication_types;
pub use replication_types::*;
pub mod scanner_types;
pub use scanner_types::*;
pub mod heal_types;
pub use heal_types::*;
pub mod request_auth_types;
pub use request_auth_types::*;
pub use s3lite_bucket_types::*;
pub use s3lite_kernel::fan_out::*;
pub mod object_lock_requests;
pub use object_lock_requests::*;
pub mod condition_values;
pub use condition_values::*;
pub mod bucket_metadata_loading;
pub use bucket_metadata_loading::*;
pub mod restore_capability_types;
pub use restore_capability_types::*;
pub mod batch_types;
pub use batch_types::*;
pub mod auth_types;
pub use auth_types::*;
pub mod pools_types;
pub use pools_types::*;
pub mod iam_types;
pub use iam_types::*;
pub use iam_support::*;
pub mod logging;
pub use logging::*;
pub mod mime_words;
pub mod proc_self;
pub mod host_stats;
pub mod net;
pub use net::*;
pub(crate) mod rpc_host;
pub use rpc_host::*;
pub mod peer_rest_client;
pub use peer_rest_client::*;
pub(crate) mod rebalancemetric_string;
pub(crate) mod rebalstatus_string;
pub mod service;
pub use service::*;
pub(crate) mod site_client;
pub use site_client::*;
pub(crate) mod site_peer;
pub use site_peer::*;
pub mod site_rpc_backend;
pub(crate) mod user_provider_utils;
pub use user_provider_utils::*;
pub(crate) mod utils;
pub use utils::*;
pub(crate) mod admin_server_info;
pub use admin_server_info::*;

// Pulled back down from the peeled crates (services split): the core needs them.
pub mod api_errors;
pub use api_errors::*;
pub(crate) mod api_headers;
pub use api_headers::*;
pub(crate) mod handler_utils;
pub use handler_utils::*;
pub(crate) mod shared_with_handlers;
pub use shared_with_handlers::*;
pub(crate) mod notification_summary;
pub use notification_summary::*;
pub(crate) mod consolelogger;
pub use consolelogger::*;
pub mod metrics;
pub use metrics::*;
pub mod metrics_resource;
pub use metrics_resource::*;
pub mod metrics_v2;
pub use metrics_v2::*;
pub(crate) mod metrics_v3_ilm;
pub use metrics_v3_ilm::*;
pub(crate) mod metrics_v3_logger_webhook;
pub use metrics_v3_logger_webhook::*;
pub(crate) mod metrics_realtime;
pub use metrics_realtime::*;
pub(crate) mod metrics_v3_cache;
pub use metrics_v3_cache::*;
pub(crate) mod metrics_v3_system_drive;
pub use metrics_v3_system_drive::*;
pub(crate) mod metrics_v3_types;
pub use metrics_v3_types::*;
pub(crate) mod local_locker;
pub(crate) mod namespace_lock;
pub use namespace_lock::*;
pub(crate) mod encryption_v1;
pub use encryption_v1::*;
pub mod metacache_peer;
pub use metacache_peer::*;
pub(crate) mod warm_backend_azure;
pub(crate) mod warm_backend_gcs;
pub(crate) mod warm_backend_remote;
#[cfg(test)]
pub(crate) use warm_backend_remote::*;
pub(crate) mod warm_backend_s3;
pub(crate) mod lowered_metrics_types;
pub use lowered_metrics_types::*;
pub use s3lite_metrics_types::*;
pub(crate) mod lowered_object_support;
pub use lowered_object_support::*;
// Pulled back down from the peeled crates (services split): the core needs them.

pub(crate) mod lowered_metrics;
pub use lowered_metrics::*;
// Pulled back down from the peeled crates (services split): the core needs them.
pub(crate) mod event_notification;
pub use event_notification::*;
pub mod config;
pub use config::*;
pub(crate) mod config_current;
pub use config_current::*;
pub mod etcd;
pub use etcd::*;
// Pulled back down from the peeled crates (services split): the core needs them.
pub(crate) mod admin_handler_utils;
pub use admin_handler_utils::*;
pub(crate) mod api_datatypes;
pub use api_datatypes::*;
pub(crate) mod api_utils;
pub use api_utils::*;
pub(crate) mod handler_api;
pub(crate) mod http_stats;
pub(crate) mod local_locker_gen;
pub use local_locker_gen::*;
pub mod lock_rest_client;
pub use lock_rest_client::*;
pub mod storage_rest_client;
pub use storage_rest_client::*;
pub mod xl_storage_disk_id_check;
pub use xl_storage_disk_id_check::*;
