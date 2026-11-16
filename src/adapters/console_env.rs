//! Installs the environment of `s3lite-console`: the console adapter reads the object-layer error mapper, the boot time,
//! the endpoint, the build constants, the data-usage snapshot and the S3 listener's TLS settings of the root through the
//! `ConsoleEnv` hook, because statics do not move into a library crate. Called once from `init_all`; the implementation
//! is stateless and reads the live statics.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_api::cmd::*;
use async_trait::async_trait;
use s3lite_console::console::backend::BackendError;
use s3lite_console::env::{set_env, ConsoleEnv, UsageSummary};
use s3lite_ctx::Ctx;
use s3lite_gostd::vendor::crypto_tls;
use std::sync::Arc;

struct RootConsoleEnv;

#[async_trait]
impl ConsoleEnv for RootConsoleEnv {
    fn api_error(&self, ctx: &Ctx, err: &anyhow::Error) -> BackendError {
        let api = toAPIError(ctx, err);
        BackendError {
            status: api.HTTPStatusCode.clamp(400, 599) as u16,
            message: api.Description.clone(),
            detail: format!("{}: {}", api.Code, api.Description),
        }
    }

    fn server_endpoint(&self) -> String {
        app().rt.srv_endpoint.read().clone()
    }

    fn build_info(&self) -> (String, String) {
        (ReleaseTag.to_string(), CommitID.to_string())
    }

    fn uptime_secs(&self) -> u64 {
        app().life.boot_time.elapsed().map(|d| d.as_secs()).unwrap_or(0)
    }

    async fn usage(&self, ctx: &Ctx, objects: Arc<dyn s3lite_api::ports::object::ObjectLayer>) -> UsageSummary {
        let usage = loadDataUsageFromBackend(&ctx.to_token(), objects).await.unwrap_or_default();
        UsageSummary { buckets: usage.BucketsCount, objects: usage.ObjectsTotalCount, bytes: usage.ObjectsTotalSize }
    }

    fn tls_config(&self, get_cert: crypto_tls::GetCertificateFunc) -> Option<crypto_tls::Config> {
        newTLSConfig(Some(get_cert))
    }
}

static ROOT_CONSOLE_ENV: RootConsoleEnv = RootConsoleEnv;

/// Hands the root's process-wide state to `s3lite-console`; false when an environment was installed before.
pub fn install_console_env() -> bool {
    set_env(&ROOT_CONSOLE_ENV)
}
