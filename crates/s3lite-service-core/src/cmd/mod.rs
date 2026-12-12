//! Layered `cmd` namespace of this crate (technique E3 of the workspace split plan): the package `cmd` is one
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
pub use s3lite_rpc_client::restore_capability::*;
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
mod heal_types_gen;
#[cfg(test)]
mod heal_types_tests;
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
pub mod batch_types;
#[cfg(test)]
mod batch_types_tests;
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
pub mod net;
pub use net::*;
pub(crate) mod rpc_host;
pub use rpc_host::*;
pub mod peer_rest_client;
pub use peer_rest_client::*;
pub(crate) mod rebalancemetric_string;
pub(crate) mod rebalstatus_string;
#[cfg(test)]
mod stringers_tests;
#[cfg(test)]
mod small_tests;
#[cfg(test)]
mod tail_gap_tests;
#[cfg(test)]
mod tail_gap2_tests;
#[cfg(test)]
mod mime_words_tests;
#[cfg(test)]
mod logging_tests;
#[cfg(test)]
mod service_tests;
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
#[cfg(test)]
mod api_headers_tests;
#[cfg(test)]
mod api_headers_reset_tests;
#[cfg(test)]
mod api_headers_collision_tests;
pub(crate) mod handler_utils;
pub use handler_utils::*;
pub(crate) mod shared_with_handlers;
pub use shared_with_handlers::*;
pub(crate) mod notification_summary;
pub use notification_summary::*;
pub(crate) mod consolelogger;
pub use s3lite_locks::*;
pub(crate) mod encryption_v1;
pub use encryption_v1::*;
pub mod metacache_peer;
pub use metacache_peer::*;
pub(crate) mod lowered_metrics_types;
pub use lowered_metrics_types::*;
pub use s3lite_metrics_types::*;
pub use s3lite_kernel::domain::kernel::bucketname::{is_reserved_or_invalid_bucket, is_sys_meta_bucket, is_sys_reserved_bucket};
pub use s3lite_kernel::domain::kernel::pathjoin::{get_key_separator, paths_join_prefix};
pub use s3lite_kernel::domain::kernel::objnames::DELETED_BUCKETS_PREFIX;
pub mod host_stats;
pub(crate) mod lowered_object_support;
pub use lowered_object_support::*;
// Pulled back down from the peeled crates (services split): the core needs them.

// Pulled back down from the peeled crates (services split): the core needs them.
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
pub mod lock_rest_client;
pub use lock_rest_client::*;
pub mod storage_rest_client;
pub use storage_rest_client::*;
pub mod xl_storage_disk_id_check;
pub use xl_storage_disk_id_check::*;

#[cfg(test)]
mod host_stats_tests;
#[cfg(test)]
mod site_rpc_backend_tests;

#[cfg(test)]
mod api_utils_tests;

#[cfg(test)]
mod memory_objects_tests;

#[cfg(test)]
mod iam_directory_tests;
