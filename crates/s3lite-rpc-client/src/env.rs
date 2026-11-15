//! Process-wide knobs of the inter-node clients (`RpcClientEnv`, hook seam of the W4 rpc-client extraction).
//!
//! The Go clients read a handful of package-level variables of the server: `globalIsTLS`, `globalInternodeTransport`,
//! the cached node auth token, `globalDriveConfig` (per-call drive timeout), the two grid managers (`globalGrid`,
//! `globalLockGrid`), and `globalIsDistErasure`. Statics do not move into a library
//! crate, so the clients reach them through this trait: the composition root installs one implementation at bootstrap
//! ([`set_env`], the first install wins), tests install their own, and [`env`] answers with the defaults below when
//! nothing is installed. Every method has a default that matches a node which has not started yet (no transport, no
//! grid, plain HTTP, 30 s drive timeout), so a client built before bootstrap fails with an error instead of panicking.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::internal::grid;
use crate::internal::http as xhttp;
use once_cell::sync::OnceCell;
use std::sync::Arc;
use std::time::Duration;

/// Per call drive operation timeout of a node whose drive config was never loaded (`config/drive` default `30s`).
pub const DEFAULT_DRIVE_MAX_TIMEOUT: Duration = Duration::from_secs(30);

/// What the clients ask of their host process.
pub trait RpcClientEnv: Send + Sync + 'static {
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
}

struct DefaultRpcClientEnv;
impl RpcClientEnv for DefaultRpcClientEnv {}

static RPC_CLIENT_ENV: OnceCell<&'static dyn RpcClientEnv> = OnceCell::new();
static DEFAULT_ENV: DefaultRpcClientEnv = DefaultRpcClientEnv;

/// Installs the environment of the clients; returns false (and keeps the first one) when one is already installed.
pub fn set_env(env: &'static dyn RpcClientEnv) -> bool {
    RPC_CLIENT_ENV.set(env).is_ok()
}

/// The installed environment, or the defaults.
pub fn env() -> &'static dyn RpcClientEnv {
    match RPC_CLIENT_ENV.get() {
        Some(e) => *e,
        None => &DEFAULT_ENV,
    }
}

/// The REST transport of the peer clients: the installed internode transport, or one that answers every request with
/// "internode transport is not initialized" (the Go build would dereference a nil transport here).
pub fn internodeTransport() -> Arc<dyn crate::internal::rest::RoundTripper> {
    match env().internode_transport() {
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
