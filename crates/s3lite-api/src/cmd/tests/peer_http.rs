//! The HTTP half of the peer REST server: the calls that stream or run long (speed tests,
//! replication backlog, network sink), against a running node.
use super::server::TestServer;
use crate::cmd::peer_rest_server::{PeerRESTServer, peer_http_router, reply};
use s3lite_config::internal::config::drive;
use s3lite_rpc_proto::cmd::{
    PEER_RESTURL, PEER_REST_ACCESS_KEY, PEER_REST_BUCKET, PEER_REST_DURATION,
    PEER_REST_METHOD_COMMIT_BINARY, PEER_REST_METHOD_DEV_NULL, PEER_REST_METHOD_DRIVE_SPEED_TEST,
    PEER_REST_METHOD_GET_REPLICATION_MRF, PEER_REST_METHOD_HEALTH, PEER_REST_METHOD_NETPERF,
    PEER_REST_METHOD_SPEED_TEST, PEER_REST_METHOD_VERIFY_BINARY, PEER_REST_RELEASE_INFO,
    PEER_REST_SHA256_SUM,
};
use s3lite_services::cmd::{DataUsageCacheIO, PoolDecommissionControl, verify};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use axum::body::Body;
use std::sync::Arc;
use tower::ServiceExt;

pub(super) struct PeerCalls {
    router: axum::Router,
    token: String,
}

pub(super) struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Reply {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

impl PeerCalls {
    pub(super) fn of(server: &TestServer) -> PeerCalls {
        PeerCalls { router: peer_http_router(Arc::new(PeerRESTServer::of(server.app))), token: server.internode_token() }
    }

    pub(super) async fn send(&self, method: &str, call: &str, query: &[(&str, &str)], body: Vec<u8>) -> Reply {
        self.send_with(method, call, query, body, &self.token).await
    }

    pub(super) async fn send_with(&self, method: &str, call: &str, query: &[(&str, &str)], body: Vec<u8>, token: &str) -> Reply {
        let query: Vec<String> = query.iter().map(|(key, value)| format!("{key}={}", percent_encoding::utf8_percent_encode(value, percent_encoding::NON_ALPHANUMERIC))).collect();
        let peer_time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos().to_string();
        let uri = format!("{PEER_REST_PATH}{call}?{}", query.join("&"));
        let request = http::Request::builder().method(method).uri(uri).header("authorization", format!("Bearer {token}")).header("x-minio-time", peer_time).header("content-length", body.len()).body(Body::from(body)).unwrap();
        let response = self.router.clone().oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        Reply { status: parts.status.as_u16(), body: axum::body::to_bytes(body, 64 << 20).await.unwrap().to_vec() }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_call_needs_a_valid_token() {
    let server = TestServer::start("peer-http-auth").await;
    let calls = PeerCalls::of(&server);
    assert_eq!(calls.send("POST", PEER_REST_METHOD_HEALTH, &[], Vec::new()).await.status, 200);
    assert_eq!(calls.send_with("POST", PEER_REST_METHOD_HEALTH, &[], Vec::new(), "").await.status, 403);
    assert_eq!(calls.send_with("POST", PEER_REST_METHOD_SPEED_TEST, &[], Vec::new(), "x.y.z").await.status, 403);
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_calls_and_calls_without_their_arguments_are_not_found() {
    let server = TestServer::start("peer-http-routes").await;
    let calls = PeerCalls::of(&server);
    assert_eq!(calls.send("POST", "/nothing", &[], Vec::new()).await.status, 404);
    assert_eq!(calls.send("GET", PEER_REST_METHOD_HEALTH, &[], Vec::new()).await.status, 404, "calls are POSTs");
    assert_eq!(calls.send("POST", PEER_REST_METHOD_VERIFY_BINARY, &[(PEER_RESTURL, "http://x/y")], Vec::new()).await.status, 404, "the checksum and the release info are required");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_calls_of_an_in_place_update_are_refused_with_the_reason() {
    let server = TestServer::start("peer-http-update").await;
    let calls = PeerCalls::of(&server);
    let verify = calls.send("POST", PEER_REST_METHOD_VERIFY_BINARY, &[(PEER_RESTURL, "http://x/y"), (PEER_REST_SHA256_SUM, "00"), (PEER_REST_RELEASE_INFO, "RELEASE.2026-01-01T00-00-00Z")], b"x".to_vec()).await;
    assert_eq!(verify.status, 403);
    assert!(verify.text().contains("in-place updates are disabled"), "{}", verify.text());
    let commit = calls.send("POST", PEER_REST_METHOD_COMMIT_BINARY, &[], Vec::new()).await;
    assert_eq!(commit.status, 403);
    assert!(commit.text().contains("in-place updates are disabled"), "{}", commit.text());
    let unauthenticated = calls.send_with("POST", PEER_REST_METHOD_COMMIT_BINARY, &[], Vec::new(), "").await;
    assert!(!unauthenticated.text().contains("in-place"), "the refusal is for nodes that authenticate");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_network_sink_takes_what_a_peer_sends() {
    let server = TestServer::start("peer-http-devnull").await;
    let calls = PeerCalls::of(&server);
    let reply = calls.send("POST", PEER_REST_METHOD_DEV_NULL, &[], vec![7u8; 300 * 1024]).await;
    assert_eq!(reply.status, 200);
    assert!(server.app.infra.net_perf_rx.rx.load(std::sync::atomic::Ordering::SeqCst) >= 300 * 1024);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_replication_backlog_of_a_bucket_is_streamed() {
    let server = TestServer::start("peer-http-mrf").await;
    let calls = PeerCalls::of(&server);
    let reply = calls.send("POST", PEER_REST_METHOD_GET_REPLICATION_MRF, &[(PEER_REST_BUCKET, "photos")], Vec::new()).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_speed_tests_need_the_object_layer_and_a_known_user() {
    let server = TestServer::start("peer-http-speed").await;
    let calls = PeerCalls::of(&server);
    let unknown = calls.send("POST", PEER_REST_METHOD_SPEED_TEST, &[(PEER_REST_ACCESS_KEY, "nobody")], Vec::new()).await;
    assert_eq!(unknown.status, 403, "{}", unknown.text());
    let drive = calls.send("POST", PEER_REST_METHOD_DRIVE_SPEED_TEST, &[("serial", "true"), ("blocksize", "4096"), ("filesize", "65536")], Vec::new()).await;
    assert_eq!(drive.status, 200, "{}", drive.text());
    let network = calls.send("POST", PEER_REST_METHOD_NETPERF, &[(PEER_REST_DURATION, "1s")], Vec::new()).await;
    assert_eq!(network.status, 200, "{}", network.text());
}
