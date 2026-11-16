//! `ConsoleEnv` contract: the port is constructor-injected (no process-wide hook), so every test owns its environment.
use async_trait::async_trait;
use s3lite_console::console::backend::BackendError;
use s3lite_console::env::{ConsoleEnv, DetachedEnv, UsageSummary};
use s3lite_ctx::Ctx;
use std::sync::Arc;

struct TestEnv;

#[async_trait]
impl ConsoleEnv for TestEnv {
    fn api_error(&self, _ctx: &Ctx, err: &anyhow::Error) -> BackendError {
        BackendError::new(418, format!("mapped: {err}"))
    }
    fn server_endpoint(&self) -> String {
        "node1:9000".to_string()
    }
    fn uptime_secs(&self) -> u64 {
        42
    }
}

#[tokio::test]
async fn a_detached_environment_answers_with_the_safe_defaults() {
    let e = DetachedEnv;
    let err = anyhow::anyhow!("boom");
    let mapped = e.api_error(&Ctx::background(), &err);
    assert_eq!((mapped.status, mapped.message.as_str()), (500, "boom"));
    assert_eq!(e.server_endpoint(), "");
    assert_eq!(e.build_info(), ("unknown".to_string(), "unknown".to_string()));
    assert_eq!(e.uptime_secs(), 0);
    assert!(e.tls_config(Arc::new(|_h| Err(anyhow::anyhow!("no cert")))).is_none(), "TLS is unavailable by default");
    assert_eq!(UsageSummary::default(), UsageSummary { buckets: 0, objects: 0, bytes: 0 });
}

#[tokio::test]
async fn two_environments_coexist_and_unset_methods_keep_their_defaults() {
    let err = anyhow::anyhow!("boom");
    let custom: Arc<dyn ConsoleEnv> = Arc::new(TestEnv);
    let detached: Arc<dyn ConsoleEnv> = Arc::new(DetachedEnv);
    assert_eq!(custom.api_error(&Ctx::background(), &err).status, 418);
    assert_eq!(detached.api_error(&Ctx::background(), &err).status, 500, "no installation order: nothing is shared");
    assert_eq!(custom.server_endpoint(), "node1:9000");
    assert_eq!(custom.uptime_secs(), 42);
    assert_eq!(custom.build_info().0, "unknown", "a method the environment does not override keeps its default");
}
