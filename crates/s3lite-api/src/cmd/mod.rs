//! Layered `cmd` namespace of the inbound crate (technique E3 of the workspace split plan): the Go package `cmd` is one
//! namespace, so the moved stems keep their `use super::*;` and find the names of the lower crates and of the relocated
//! items here, exactly as they found them in the monolith; the services stems arrive through the glob re-export below.
#![warn(unused_must_use)]

// Names of the lower crates (private `use`: visible to the child modules through their `use super::*`, not re-exported).
pub use s3lite_sysio::fsmode::FileMode;
use anyhow::anyhow;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
// The application layer (s3lite-services): its whole `cmd` namespace is part of ours.
pub use s3lite_services::cmd::*;

pub(crate) mod admin_bucket_handlers;
pub use admin_bucket_handlers::*;
pub(crate) mod admin_handlers_config_kv;
pub use admin_handlers_config_kv::*;
pub(crate) mod admin_handlers_idp_config;
pub use admin_handlers_idp_config::*;
pub(crate) mod admin_handlers_idp_ldap;
pub use admin_handlers_idp_ldap::*;
pub(crate) mod admin_handlers_idp_openid;
pub(crate) mod admin_handlers_pools;
pub(crate) mod admin_handlers_site_replication;
pub use admin_handlers_site_replication::*;
pub(crate) mod admin_handlers_users;
pub use admin_handlers_users::*;
pub(crate) mod admin_handlers;
pub use admin_handlers::*;
pub(crate) mod admin_router;
pub use admin_router::*;
pub(crate) mod bootstrap_peer_server;
pub use bootstrap_peer_server::*;
pub(crate) mod bootstrap_peer_server_gen;
pub(crate) mod bucket_federation;
pub use bucket_federation::*;
pub mod grid;
pub use grid::*;
pub(crate) mod healthcheck_handler;
pub use healthcheck_handler::*;
pub(crate) mod healthcheck_router;
pub use healthcheck_router::*;
pub(crate) mod console_router;
pub use console_router::*;
pub(crate) mod kms_handlers;
pub use kms_handlers::*;
pub(crate) mod lock_rest_server;
pub(crate) use lock_rest_server::*;
pub(crate) mod metrics_router;
pub(crate) use metrics_router::*;
pub(crate) mod metrics_v3_handler;
pub(crate) use metrics_v3_handler::*;
pub(crate) mod peer_rest_server;
pub(crate) use peer_rest_server::*;
pub(crate) mod peer_s3_server;
pub use peer_s3_server::*;
pub(crate) mod rebalance_admin;
pub mod api_v1;
pub use api_v1::admin_routes;
pub mod rest_kit;
pub use rebalance_admin::*;
pub(crate) mod routers;
pub use routers::*;
pub(crate) mod storage_rest_read_plan;
pub use storage_rest_read_plan::*;
pub(crate) mod storage_rest_server_guard;
pub(crate) use storage_rest_server_guard::*;
pub(crate) mod storage_rest_server;
pub use storage_rest_server::*;
pub(crate) mod sts_datatypes;
pub use sts_datatypes::*;
pub(crate) mod sts_errors;
pub use sts_errors::*;
pub(crate) mod sts_handlers;
pub use sts_handlers::*;
pub(crate) mod tier_handlers;
pub(crate) mod batch_admin_handlers;
pub use batch_admin_handlers::*;
pub(crate) mod metacache_walk_rest;

#[cfg(test)]
mod tests;

/// io.CopyN for the request-body drains: how many bytes were copied and why the copy stopped early (`StreamEnd` when
/// the source ended before `n` bytes, otherwise the read or write error); `None` when all `n` bytes were copied.
pub(crate) async fn copy_n_end<W, R>(destination: &mut W, source: &mut R, n: i64) -> (i64, Option<anyhow::Error>)
where
    W: tokio::io::AsyncWrite + Unpin + ?Sized,
    R: tokio::io::AsyncRead + Unpin + ?Sized,
{
    let (copied, res) = s3lite_rt::io::copy_n(destination, source, n.max(0) as u64).await;
    let err = match res {
        Ok(true) => None,
        Ok(false) => Some(anyhow::Error::new(s3lite_errkit::StreamEnd)),
        Err(error) => Some(error.into()),
    };
    (copied as i64, err)
}
