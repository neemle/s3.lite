//! The shared fixture of the integration tests: an S3 stub on its own runtime and a `GatewayEnv` that points the gateways
//! at it and knows two built-in users (one permanent, one with temporary credentials).
#![allow(dead_code)]
use crate::s3stub::S3Stub;
use async_trait::async_trait;
use parking_lot::Mutex;
use s3lite_auth::auth;
use s3lite_gateway_ftp::env::{GatewayCtx, GatewayEnv};
use s3lite_http::internal::http::{reqBody, RoundTripper, Transport};
use s3lite_time::Timestamp;
use s3lite_admin_types as admin_types;
use std::sync::{Arc, OnceLock};

pub const USER: &str = "alice";
pub const SECRET: &str = "alice-secret";
pub const TEMP_USER: &str = "tmp-user";
pub const TEMP_TOKEN: &str = "session-token-1";

pub struct Fixture {
    pub stub: S3Stub,
    pub traces: Mutex<Vec<admin_types::TraceInfo>>,
    port: u16,
    gw: OnceLock<Arc<GatewayCtx>>,
}

impl Fixture {
    /// The gateway context over this fixture's environment (what the composition root passes to the front ends).
    pub fn gw(&self) -> Arc<GatewayCtx> {
        self.gw.get().expect("fixture() builds the context").clone()
    }
}

struct TestEnv(&'static Fixture);

// Closes every connection after its response: the fixture is shared by tests that each run on their own runtime, and a
// pooled keep-alive connection stays bound to the runtime of the test that opened it ("dispatch task is gone").
struct NoKeepAlive(Transport);

#[async_trait]
impl RoundTripper for NoKeepAlive {
    async fn RoundTripStreaming(&self, mut r: http::Request<reqBody>) -> anyhow::Result<http::Response<reqBody>> {
        r.headers_mut().insert(http::header::CONNECTION, http::HeaderValue::from_static("close"));
        self.0.RoundTripStreaming(r).await
    }
}

#[async_trait]
impl GatewayEnv for TestEnv {
    fn srv_port(&self) -> String {
        self.0.port.to_string()
    }
    fn region(&self) -> String {
        "eu-test".to_string()
    }
    fn local_node_name(&self) -> String {
        "node-1".to_string()
    }
    fn banner(&self) -> (String, String, String) {
        ("s3.lite".to_string(), "AGPLv3".to_string(), "test-build".to_string())
    }
    // The fixture is shared by tests that each run on their own runtime: a pooled keep-alive connection would stay bound
    // to the runtime of the test that opened it ("dispatch task is gone"), so every request opens its own connection.
    fn client_transport(&self) -> std::sync::Arc<dyn RoundTripper> {
        std::sync::Arc::new(NoKeepAlive(Transport::default()))
    }
    fn publish_trace(&self, info: admin_types::TraceInfo) {
        self.0.traces.lock().push(info);
    }
    async fn user(&self, name: &str) -> Option<auth::Credentials> {
        match name {
            USER => Some(auth::Credentials { AccessKey: USER.into(), SecretKey: SECRET.into(), ..Default::default() }),
            TEMP_USER => Some(auth::Credentials {
                AccessKey: TEMP_USER.into(),
                SecretKey: "tmp-secret".into(),
                SessionToken: TEMP_TOKEN.into(),
                Expiration: Timestamp::now() + chrono::Duration::hours(1),
                ..Default::default()
            }),
            _ => None,
        }
    }
}

/// fixture starts the stub (once per test binary) and builds the gateway context over the environment.
pub fn fixture() -> &'static Fixture {
    static FIXTURE: OnceLock<&'static Fixture> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        // the stub lives on a runtime of its own: every #[tokio::test] has a runtime that ends with the test
        let stub = S3Stub::start_on_thread();
        let port = stub.port;
        let f: &'static Fixture = Box::leak(Box::new(Fixture { stub, traces: Mutex::new(Vec::new()), port, gw: OnceLock::new() }));
        let _ = f.gw.set(GatewayCtx::new(Arc::new(TestEnv(f))));
        f
    })
}

/// unique bucket name per test (the stub is shared)
pub fn bucket(tag: &str) -> String {
    format!("{tag}-{}", uuid_like())
}

fn uuid_like() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    format!("{:x}{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst))
}
