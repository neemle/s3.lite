//! What the console reads from the running server: the [`ConsoleEnv`] port (constructor-injected, no process-wide hook).
//!
//! The console adapter needs a handful of facts of the server that lives above it: the S3 error mapper (`toAPIError`),
//! the endpoint clients use, the build constants, the boot time, the data-usage snapshot and the S3 listener's TLS
//! settings (`newTLSConfig`). The composition root implements [`ConsoleEnv`] (`adapters::console_env`) and hands one
//! `Arc<dyn ConsoleEnv>` to [`crate::console_objects::ObjectLayerBackend::new`] and to
//! [`crate::shims::consoleapi::Server::UseEnv`]; nothing is installed process-wide.
//!
//! [`DetachedEnv`] is the implementation for library use and tests (no server behind it): errors map to HTTP 500 with the
//! error text, the endpoint is empty, the build is `unknown`, uptime is zero, usage is empty and TLS is not available (the
//! https listener then refuses to start).
use crate::console::backend::BackendError;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_gostd::vendor::crypto_tls::{self, GetCertificateFunc};
use s3lite_ports::ports::object::ObjectLayer;
use std::sync::Arc;

/// Totals of the data-usage snapshot shown on the console dashboard (all zero while no snapshot exists).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UsageSummary {
    pub buckets: u64,
    pub objects: u64,
    pub bytes: u64,
}

/// What the console needs from the running server. Every method has the detached default documented in the module.
#[async_trait]
pub trait ConsoleEnv: Send + Sync + 'static {
    /// Maps an object-layer error to the HTTP status and message of the S3 API (`toAPIError`).
    fn api_error(&self, ctx: &Ctx, err: &anyhow::Error) -> BackendError {
        BackendError::new(500, err.to_string())
    }
    /// `globalSrvEndpoint`: the address clients use to reach the S3 API (empty before the server is up).
    fn server_endpoint(&self) -> String {
        String::new()
    }
    /// `(ReleaseTag, CommitID)` of the running build.
    fn build_info(&self) -> (String, String) {
        ("unknown".to_string(), "unknown".to_string())
    }
    /// Seconds since `globalBootTime`.
    fn uptime_secs(&self) -> u64 {
        0
    }
    /// The totals of the last data-usage snapshot (`loadDataUsageFromBackend`).
    async fn usage(&self, ctx: &Ctx, objects: Arc<dyn ObjectLayer>) -> UsageSummary {
        UsageSummary::default()
    }
    /// Whether `ip` (a bare address) is an allow-listed reverse proxy whose `X-Real-IP` / `X-Forwarded-For` the login
    /// throttle may believe (the LDAP STS trusted-proxy list); nobody is trusted by default.
    fn is_trusted_proxy(&self, ip: &str) -> bool {
        false
    }
    /// The TLS settings of the S3 listener (min TLS 1.2, cipher policy, client identity) with `get_cert` as the
    /// certificate source (`newTLSConfig`); `None` when TLS is not available.
    fn tls_config(&self, get_cert: GetCertificateFunc) -> Option<crypto_tls::Config> {
        None
    }
}

/// The environment of a console that is not attached to a server (library use, unit tests): every method keeps its default.
pub struct DetachedEnv;
impl ConsoleEnv for DetachedEnv {}
