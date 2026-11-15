//! Process-wide server state the console reads (hook seam, W4).
//!
//! The console adapter used to read a handful of statics of the root crate: the S3 error mapper (`toAPIError`), the
//! boot time, `globalSrvEndpoint`, the build constants (`ReleaseTag`, `CommitID`), the data-usage loader and the S3
//! listener's TLS settings (`newTLSConfig`). Statics do not move into a library crate: the code calls [`env`] and the
//! root installs one implementation of [`ConsoleEnv`] at bootstrap (`bootstrap::console_env::install_console_env`),
//! the same way `s3lite-types` does with `ServerEnv`.
//!
//! Before an environment is installed (library use, unit tests) every method answers with a safe default: errors map
//! to HTTP 500 with the error text, the endpoint is empty, the build is `unknown`, uptime is zero, usage is empty and
//! TLS is not available (the https listener then refuses to start). The environment is installed at most once; later
//! calls are ignored (the root implementation is stateless and reads the live statics on every call).
use crate::console::backend::BackendError;
use async_trait::async_trait;
use once_cell::sync::OnceCell;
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

/// What the console needs from the running server. Every method has the pre-start default documented in the module.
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
    /// The TLS settings of the S3 listener (min TLS 1.2, cipher policy, client identity) with `get_cert` as the
    /// certificate source (`newTLSConfig`); `None` when TLS is not available.
    fn tls_config(&self, get_cert: GetCertificateFunc) -> Option<crypto_tls::Config> {
        None
    }
}

struct PreStartEnv;
impl ConsoleEnv for PreStartEnv {}

static CONSOLE_ENV: OnceCell<&'static dyn ConsoleEnv> = OnceCell::new();
static PRE_START: PreStartEnv = PreStartEnv;

/// Installs the console environment; returns false (and keeps the first one) when one is already installed.
pub fn set_env(env: &'static dyn ConsoleEnv) -> bool {
    CONSOLE_ENV.set(env).is_ok()
}

/// The installed environment, or the pre-start defaults.
pub fn env() -> &'static dyn ConsoleEnv {
    match CONSOLE_ENV.get() {
        Some(e) => *e,
        None => &PRE_START,
    }
}
