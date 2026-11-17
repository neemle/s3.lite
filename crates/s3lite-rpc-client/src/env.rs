//! What the inter-node clients ask of their host process (`RpcClientHost`).
//!
//! The Go clients read a handful of package-level variables of the server: `globalIsTLS`, `globalInternodeTransport`,
//! the cached node auth token, `globalDriveConfig` (per-call drive timeout), the two grid managers (`globalGrid`,
//! `globalLockGrid`), and `globalIsDistErasure`. Statics do not move into a library
//! crate, so the clients reach them through this trait: the constructors of the clients take an `Arc<dyn RpcClientHost>`
//! and the client keeps it, so there is no installer and two hosts can live in one process. [`DefaultRpcClientHost`]
//! has the defaults of a node which has not started yet (no transport, no grid, plain HTTP, 30 s drive timeout), so a
//! client built before bootstrap fails with an error instead of panicking.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::internal::grid;
use crate::internal::http as xhttp;
use std::sync::Arc;
use std::time::Duration;

/// Per call drive operation timeout of a node whose drive config was never loaded (`config/drive` default `30s`).
pub const DEFAULT_DRIVE_MAX_TIMEOUT: Duration = Duration::from_secs(30);

/// What the clients ask of their host process.
pub trait RpcClientHost: Send + Sync + 'static {
    /// `globalIsTLS`: peers are reached with `https` instead of `http` (the peer REST client builds its URL from it).
    fn is_tls(&self) -> bool {
        false
    }

    /// `globalInternodeTransport`: the HTTP transport of the inter-node REST calls; `None` before the server started.
    fn internode_transport(&self) -> Option<Arc<dyn xhttp::RoundTripper>> {
        None
    }

    /// `newCachedAuthToken()`: the bearer token the REST clients send (called once per request). Default: no token.
    fn cached_auth_token(&self) -> Box<dyn Fn() -> String + Send + Sync> {
        Box::new(String::new)
    }

    /// The prefix of internal metadata keys on the wire (`S3LITE_INTERNAL_META_PREFIX`): `FileInfo` metadata is sent
    /// with it and received under either spelling. All nodes of a cluster use the same value.
    fn meta_prefix(&self) -> s3lite_kernel::domain::kernel::metaprefix::MetaPrefix {
        s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::default()
    }

    /// `globalDriveConfig.GetMaxTimeout()`: deadline of one remote drive / peer-S3 call.
    fn drive_max_timeout(&self) -> Duration {
        DEFAULT_DRIVE_MAX_TIMEOUT
    }

    /// `globalGrid`: the grid manager of the storage / peer calls; `None` until the grid is started.
    fn grid(&self) -> Option<Arc<grid::Manager>> {
        None
    }

    /// `globalLockGrid`: the grid manager of the lock calls; `None` until the lock grid is started.
    fn lock_grid(&self) -> Option<Arc<grid::Manager>> {
        None
    }

    /// `globalIsDistErasure`: this node is part of a distributed erasure deployment.
    fn is_dist_erasure(&self) -> bool {
        false
    }

    /// `globalSrvPort`: the port this node listens on (its own endpoint among the peers).
    fn srv_port(&self) -> String {
        "9000".to_string()
    }
}

/// The host of a node that has not started (and of library users and tests): every method is the default.
pub struct DefaultRpcClientHost;
impl RpcClientHost for DefaultRpcClientHost {}

pub fn internodeTransport(host: &dyn RpcClientHost) -> Arc<dyn crate::internal::rest::RoundTripper> {
    match host.internode_transport() {
        Some(t) => Arc::new(xhttp::restAdapter(t)),
        None => Arc::new(NoTransport),
    }
}

struct NoTransport;

#[async_trait::async_trait]
impl crate::internal::rest::RoundTripper for NoTransport {
    async fn RoundTrip(
        &self,
        _req: crate::internal::rest::HttpRequest,
    ) -> anyhow::Result<crate::internal::rest::HttpResponse> {
        Err(anyhow::anyhow!("internode transport is not initialized"))
    }
}
