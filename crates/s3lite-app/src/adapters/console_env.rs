//! The environment of `s3lite-console`: the console adapter reads the object-layer error mapper, the boot time, the
//! endpoint, the build constants, the data-usage snapshot and the S3 listener's TLS settings of the root through the
//! `ConsoleEnv` port. The implementation is stateless and reads the live process state; the composition root builds one
//! with [`root_console_env`] and passes it to the console's constructors (nothing is installed process-wide).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::cmd::App;
use s3lite_api::cmd::*;
use async_trait::async_trait;
use s3lite_console::console::backend::BackendError;
use s3lite_console::env::{ConsoleEnv, UsageSummary};
use s3lite_ctx::Ctx;
use s3lite_tlskit::{GetCertificateFunc, ServerTlsConfig};
use std::sync::Arc;

struct RootConsoleEnv {
    app: App,
}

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
        self.app.rt.srv_endpoint.read().clone()
    }

    fn build_info(&self) -> (String, String) {
        (ReleaseTag.to_string(), CommitID.to_string())
    }

    fn uptime_secs(&self) -> u64 {
        self.app.life.boot_time.elapsed().map(|d| d.as_secs()).unwrap_or(0)
    }

    async fn usage(&self, ctx: &Ctx, objects: Arc<dyn s3lite_api::ports::object::ObjectLayer>) -> UsageSummary {
        let usage = loadDataUsageFromBackend(&ctx.to_token(), objects).await.unwrap_or_default();
        UsageSummary { buckets: usage.BucketsCount, objects: usage.ObjectsTotalCount, bytes: usage.ObjectsTotalSize }
    }

    fn is_trusted_proxy(&self, ip: &str) -> bool {
        self.app.iam.iam_sys.as_ref().map(|iam| iam.LDAPConfig.read().IsSTSTrustedProxy(ip)).unwrap_or(false)
    }

    fn tls_config(&self, get_cert: GetCertificateFunc) -> Option<ServerTlsConfig> {
        newTLSConfig(Some(get_cert))
    }
}

/// The console's view of this server, to be handed to the console constructors.
pub fn root_console_env(app: App) -> Arc<dyn ConsoleEnv> {
    Arc::new(RootConsoleEnv { app })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_with_endpoint(endpoint: &str) -> App {
        let state: App = Box::leak(Box::new(AppState::new()));
        *state.rt.srv_endpoint.write() = endpoint.to_string();
        state
    }

    #[test]
    fn each_environment_reads_the_state_it_was_built_over() {
        let (a, b) = (root_console_env(state_with_endpoint("http://a:9000")), root_console_env(state_with_endpoint("http://b:9000")));
        assert_eq!(a.server_endpoint(), "http://a:9000");
        assert_eq!(b.server_endpoint(), "http://b:9000");
    }
}
