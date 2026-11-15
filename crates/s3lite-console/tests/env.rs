//! `ConsoleEnv` hook contract. Its own test binary: the environment is process-wide and installed at most once.
use async_trait::async_trait;
use s3lite_console::console::backend::BackendError;
use s3lite_console::env::{env, set_env, ConsoleEnv, UsageSummary};
use s3lite_ctx::Ctx;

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

struct OtherEnv;
impl ConsoleEnv for OtherEnv {
    fn uptime_secs(&self) -> u64 {
        7
    }
}

#[tokio::test]
async fn defaults_then_first_install_wins() {
    // before an installation: the pre-start answers
    let e = env();
    let err = anyhow::anyhow!("boom");
    let mapped = e.api_error(&Ctx::background(), &err);
    assert_eq!((mapped.status, mapped.message.as_str()), (500, "boom"));
    assert_eq!(e.server_endpoint(), "");
    assert_eq!(e.build_info(), ("unknown".to_string(), "unknown".to_string()));
    assert_eq!(e.uptime_secs(), 0);
    assert!(e.tls_config(std::sync::Arc::new(|_h| Err(anyhow::anyhow!("no cert")))).is_none(), "TLS is unavailable by default");

    static FIRST: TestEnv = TestEnv;
    static SECOND: OtherEnv = OtherEnv;
    assert!(set_env(&FIRST), "the first installation is accepted");
    assert!(!set_env(&SECOND), "a second installation is refused");

    let e = env();
    assert_eq!(e.api_error(&Ctx::background(), &err).status, 418);
    assert_eq!(e.server_endpoint(), "node1:9000");
    assert_eq!(e.uptime_secs(), 42, "the first environment stays installed");
    // methods the installed environment does not override keep their defaults
    assert_eq!(e.build_info().0, "unknown");
    assert_eq!(UsageSummary::default(), UsageSummary { buckets: 0, objects: 0, bytes: 0 });
}
