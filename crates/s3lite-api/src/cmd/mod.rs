//! Layered `cmd` namespace of the inbound crate (technique E3 of the workspace split plan): the Go package `cmd` is one
//! namespace, so the moved stems keep their `use super::*;` and find the names of the lower crates and of the relocated
//! items here, exactly as they found them in the monolith; the services stems arrive through the glob re-export below.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

// Names of the lower crates (private `use`: visible to the child modules through their `use super::*`, not re-exported).
pub use s3lite_sysio::fsmode::FileMode;
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_ports::cmd::*;
use s3lite_xl_storage::cmd::*;
use s3lite_metacache::cmd::*;
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_proto::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_etcd::cmd::*;
use s3lite_types::reloc::{
    api_errors::*, api_shapes::*, erasure::*, hostnet::*, iam::*, ilm::*, layout::*, locking::*, misc::*, readers::*,
    replication::*, reserved::*, usage::*, usage_cache::*, xl_consts::*,
};
use s3lite_kernel::domain::kernel::hostaddr::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_kernel::domain::kernel::pathjoin::pathJoin;
use s3lite_kernel::domain::kernel::global_context::GlobalContext;
pub use crate::domain::kernel::dynamic_timeouts::*;
pub use crate::domain::types::erasure_errors::*;
pub use crate::domain::types::format_meta::*;
pub use crate::domain::types::hasher::*;
pub use crate::domain::types::last_minute::*;
pub use crate::domain::types::typed_errors::*;
pub use crate::domain::types::batch_job_common_types::*;
// The application layer (s3lite-services): its whole `cmd` namespace is part of ours.
pub use s3lite_services::cmd::*;

pub mod acl_handlers;
pub use acl_handlers::*;
pub mod admin_bucket_handlers;
pub use admin_bucket_handlers::*;
pub mod admin_handlers_config_kv;
pub use admin_handlers_config_kv::*;
pub mod admin_handlers_idp_config;
pub use admin_handlers_idp_config::*;
pub mod admin_handlers_idp_ldap;
pub use admin_handlers_idp_ldap::*;
pub mod admin_handlers_idp_openid;
pub use admin_handlers_idp_openid::*;
pub mod admin_handlers_pools;
pub use admin_handlers_pools::*;
pub mod admin_handlers_site_replication;
pub use admin_handlers_site_replication::*;
pub mod admin_handlers_users;
pub use admin_handlers_users::*;
pub mod admin_handlers;
pub use admin_handlers::*;
pub mod admin_router;
pub use admin_router::*;
pub mod api_resources;
pub use api_resources::*;
pub mod api_router;
pub use api_router::*;
pub mod bootstrap_peer_server;
pub use bootstrap_peer_server::*;
pub mod bootstrap_peer_server_gen;
pub use bootstrap_peer_server_gen::*;
pub mod bucket_cors_handlers;
pub use bucket_cors_handlers::*;
pub mod bucket_encryption_handlers;
pub use bucket_encryption_handlers::*;
pub mod bucket_handlers;
pub use bucket_handlers::*;
pub mod bucket_lifecycle_handlers;
pub use bucket_lifecycle_handlers::*;
pub mod bucket_listobjects_handlers;
pub use bucket_listobjects_handlers::*;
pub mod bucket_notification_handlers;
pub use bucket_notification_handlers::*;
pub mod bucket_policy_handlers;
pub use bucket_policy_handlers::*;
pub mod bucket_replication_handlers;
pub use bucket_replication_handlers::*;
pub mod bucket_versioning_handler;
pub use bucket_versioning_handler::*;
pub mod copy_part_range;
pub use copy_part_range::*;
pub mod crossdomain_xml_handler;
pub use crossdomain_xml_handler::*;
pub mod dummy_handlers;
pub use dummy_handlers::*;
pub mod generic_handlers;
pub use generic_handlers::*;
pub mod generic_handlers_contrib;
pub use generic_handlers_contrib::*;
pub mod grid;
pub use grid::*;
pub mod healthcheck_handler;
pub use healthcheck_handler::*;
pub mod healthcheck_router;
pub use healthcheck_router::*;
pub mod kms_handlers;
pub use kms_handlers::*;
pub mod kms_router;
pub use kms_router::*;
pub mod listen_notification_handlers;
pub use listen_notification_handlers::*;
pub mod lock_rest_server;
pub use lock_rest_server::*;
pub mod metrics_router;
pub use metrics_router::*;
pub mod metrics_v3_handler;
pub use metrics_v3_handler::*;
pub mod object_handlers_common;
pub use object_handlers_common::*;
pub mod object_handlers;
pub use object_handlers::*;
pub mod object_lambda_handlers;
pub use object_lambda_handlers::*;
pub mod object_multipart_handlers;
pub use object_multipart_handlers::*;
pub mod peer_rest_server;
pub use peer_rest_server::*;
pub mod peer_s3_server;
pub use peer_s3_server::*;
pub mod postpolicyform;
pub use postpolicyform::*;
pub mod rebalance_admin;
pub use rebalance_admin::*;
pub mod routers;
pub use routers::*;
pub mod s3_zip_handlers;
pub use s3_zip_handlers::*;
pub mod storage_rest_read_plan;
pub use storage_rest_read_plan::*;
pub mod storage_rest_server_guard;
pub use storage_rest_server_guard::*;
pub mod storage_rest_server;
pub use storage_rest_server::*;
pub mod sts_datatypes;
pub use sts_datatypes::*;
pub mod sts_errors;
pub use sts_errors::*;
pub mod sts_handlers;
pub use sts_handlers::*;
pub mod stserrorcode_string;
pub use stserrorcode_string::*;
pub mod tier_handlers;
pub use tier_handlers::*;
pub mod update_notifier;
pub use update_notifier::*;
pub mod update;
pub use update::*;
pub mod batch_admin_handlers;
pub use batch_admin_handlers::*;
pub mod iam_replication_admin_handlers;
pub use iam_replication_admin_handlers::*;
pub mod erasure_multipart_admin_handlers;
pub use erasure_multipart_admin_handlers::*;
pub mod metacache_walk_rest;
pub use metacache_walk_rest::*;

/// io.CopyN for the request-body drains: how many bytes were copied and why the copy stopped early (`StreamEnd` when
/// the source ended before `n` bytes, otherwise the read or write error); `None` when all `n` bytes were copied.
pub(crate) async fn copy_n_end<W, R>(dst: &mut W, src: &mut R, n: i64) -> (i64, Option<anyhow::Error>)
where
    W: tokio::io::AsyncWrite + Unpin + ?Sized,
    R: tokio::io::AsyncRead + Unpin + ?Sized,
{
    let (copied, res) = s3lite_rt::io::copy_n(dst, src, n.max(0) as u64).await;
    let err = match res {
        Ok(true) => None,
        Ok(false) => Some(anyhow::Error::new(s3lite_errkit::StreamEnd)),
        Err(e) => Some(e.into()),
    };
    (copied as i64, err)
}
