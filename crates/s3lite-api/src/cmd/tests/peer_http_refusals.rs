//! The HTTP half of the peer REST server in the cases the calls of a healthy peer do not reach: a node that has not started, a
//! known user running a speed test, a network sink that breaks off, and the pieces that size them.
use super::server::TestServer;
use crate::admin_types;
use crate::cmd::peer_rest_server::{
    PeerRESTServer, encode_mrf_entries, is_unstable_disconnect, peer_http_router,
    speed_test_duration,
};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_rpc_proto::cmd::{
    PEER_RESTURL, PEER_REST_ACCESS_KEY, PEER_REST_BUCKET, PEER_REST_CONCURRENT, PEER_REST_DURATION,
    PEER_REST_ENABLE_MULTIPART, PEER_REST_ENABLE_SHA256, PEER_REST_METHOD_COMMIT_BINARY,
    PEER_REST_METHOD_DEV_NULL, PEER_REST_METHOD_DRIVE_SPEED_TEST,
    PEER_REST_METHOD_GET_REPLICATION_MRF, PEER_REST_METHOD_HEALTH, PEER_REST_METHOD_NETPERF,
    PEER_REST_METHOD_SPEED_TEST, PEER_REST_METHOD_VERIFY_BINARY, PEER_REST_PATH,
    PEER_REST_RELEASE_INFO, PEER_REST_SHA256_SUM, PEER_REST_SIZE, PEER_REST_STORAGE_CLASS,
};
use s3lite_services::cmd::{
    AppState, AuthPorts, DataUsageCacheIO, GLOBAL_NET_PERF_MIN_DURATION, PoolDecommissionControl,
    SpeedTestResult, TierLookup, authenticate_node,
};
use s3lite_types::domain::types::typed_errors::PeerError;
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
use anyhow::anyhow;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use axum::body::Body;
use bytes::Bytes;
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

struct Calls {
    router: axum::Router,
    token: String,
}

struct Answer {
    status: u16,
    body: Vec<u8>,
}

impl Answer {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// The payload of a keep-alive reply, or the text of its failure.
    fn keepalive(&self) -> std::result::Result<Vec<u8>, String> {
        let body: Vec<u8> = self.body.iter().copied().skip_while(|byte| *byte == b' ').collect();
        match body.first() {
            Some(0) => Ok(body[1..].to_vec()),
            _ => Err(String::from_utf8_lossy(body.get(1..).unwrap_or_default()).into_owned()),
        }
    }
}

impl Calls {
    fn of(app: &'static AppState) -> Calls {
        let token = authenticate_node(&app.iam.active_cred.read().access_key, &app.iam.active_cred.read().secret_key).expect("a token");
        Calls { router: peer_http_router(Arc::new(PeerRESTServer::of(app))), token }
    }

    /// The calls of a node that has not started: root credentials, no object layer.
    fn of_unstarted_node() -> Calls {
        let app: &'static AppState = Box::leak(Box::new(AppState::new()));
        *app.iam.active_cred.write() = crate::internal::auth::Credentials { access_key: "rootaccesskey".into(), secret_key: "rootsecretkey1234".into(), ..Default::default() };
        Calls::of(app)
    }

    async fn send(&self, call: &str, query: &[(&str, &str)], body: Body) -> Answer {
        let query: Vec<String> = query.iter().map(|(key, value)| format!("{key}={}", percent_encoding::utf8_percent_encode(value, percent_encoding::NON_ALPHANUMERIC))).collect();
        let peer_time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos().to_string();
        let request = http::Request::builder().method("POST").uri(format!("{PEER_REST_PATH}{call}?{}", query.join("&"))).header("authorization", format!("Bearer {}", self.token)).header("x-minio-time", peer_time).body(body).unwrap();
        let response = self.router.clone().oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        Answer { status: parts.status.as_u16(), body: axum::body::to_bytes(body, 64 << 20).await.unwrap().to_vec() }
    }
}

/// Every call of the peer server with the keys of its query it cannot go without.
const CALLS: [(&str, &[&str]); 8] = [
    (PEER_REST_METHOD_HEALTH, &[]),
    (PEER_REST_METHOD_VERIFY_BINARY, &[PEER_RESTURL, PEER_REST_SHA256_SUM, PEER_REST_RELEASE_INFO]),
    (PEER_REST_METHOD_COMMIT_BINARY, &[]),
    (PEER_REST_METHOD_GET_REPLICATION_MRF, &[PEER_REST_BUCKET]),
    (PEER_REST_METHOD_SPEED_TEST, &[]),
    (PEER_REST_METHOD_DRIVE_SPEED_TEST, &[]),
    (PEER_REST_METHOD_NETPERF, &[]),
    (PEER_REST_METHOD_DEV_NULL, &[]),
];

#[tokio::test(flavor = "multi_thread")]
async fn no_call_of_a_peer_is_served_without_a_valid_token() {
    let calls = Calls::of_unstarted_node();
    for (call, keys) in CALLS {
        let query: Vec<String> = keys.iter().map(|key| format!("{key}=x")).collect();
        let bare = http::Request::builder().method("POST").uri(format!("{PEER_REST_PATH}{call}?{}", query.join("&"))).body(Body::empty()).unwrap();
        let response = calls.router.clone().oneshot(bare).await.unwrap();
        assert_eq!(response.status(), 403, "{call}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_speed_tests_of_a_node_that_has_not_started_are_refused() {
    let calls = Calls::of_unstarted_node();
    for call in [PEER_REST_METHOD_SPEED_TEST, PEER_REST_METHOD_DRIVE_SPEED_TEST] {
        let answer = calls.send(call, &[], Body::empty()).await;
        assert_eq!(answer.status, 403, "{call}");
        assert_eq!(answer.text(), PeerError::ServerNotInitialized.to_string(), "{call}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_known_user_runs_an_object_speed_test_on_the_node() {
    let server = TestServer::start_listening("peer-speed-user").await;
    let calls = Calls::of(server.app);
    server.make_bucket("speedbucket").await;
    let query = [(PEER_REST_ACCESS_KEY, "rootaccesskey"), (PEER_REST_BUCKET, "speedbucket"), (PEER_REST_SIZE, "4096"), (PEER_REST_CONCURRENT, "2"), (PEER_REST_DURATION, "1s"), (PEER_REST_STORAGE_CLASS, "STANDARD"), (PEER_REST_ENABLE_SHA256, "true"), (PEER_REST_ENABLE_MULTIPART, "false")];
    let answer = calls.send(PEER_REST_METHOD_SPEED_TEST, &query, Body::empty()).await;
    assert_eq!(answer.status, 200, "{}", answer.text());
    let payload = answer.keepalive().expect("the speed test ends");
    let result: SpeedTestResult = s3lite_rpc_client::gob::new_decoder(payload.as_slice()).decode_value().expect("the result as gob");
    assert_eq!(result.error, "", "{result:?}");
    assert!(result.uploads > 0 && result.downloads > 0, "{result:?}");
    let nobody = calls.send(PEER_REST_METHOD_SPEED_TEST, &[(PEER_REST_ACCESS_KEY, "nobody")], Body::empty()).await;
    assert_eq!(nobody.status, 403);
}

#[test]
fn a_speed_test_runs_as_long_as_it_is_asked_and_ten_seconds_when_it_is_not() {
    assert_eq!(speed_test_duration("30s"), Duration::from_secs(30));
    for unusable in ["", "0s", "nonsense"] {
        assert_eq!(speed_test_duration(unusable), Duration::from_secs(10), "{unusable:?}");
    }
}

#[test]
fn a_network_sink_that_breaks_off_early_is_a_disconnection_worth_logging() {
    let broken = anyhow!("connection reset");
    assert!(is_unstable_disconnect(&broken, Duration::from_secs(1)));
    assert!(!is_unstable_disconnect(&broken, GLOBAL_NET_PERF_MIN_DURATION), "the test had run its minimum");
    assert!(!is_unstable_disconnect(&anyhow::Error::new(s3lite_errkit::StreamEnd), Duration::ZERO), "a body that ended is not a disconnection");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_network_sink_whose_body_fails_ends_the_call_quietly() {
    let server = TestServer::start("peer-devnull-broken").await;
    let calls = Calls::of(server.app);
    let chunks = vec![Ok(Bytes::from_static(b"some bytes")), Err(std::io::Error::new(std::io::ErrorKind::ConnectionReset, "reset by peer"))];
    let answer = calls.send(PEER_REST_METHOD_DEV_NULL, &[], Body::from_stream(futures::stream::iter(chunks))).await;
    assert_eq!(answer.status, 200);
    assert_eq!(server.app.infra.net_perf_rx.rx.load(std::sync::atomic::Ordering::SeqCst), 10);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_backlog_of_replication_is_encoded_entry_by_entry_and_stops_with_its_reader() {
    let entry = |object: &str| admin_types::ReplicationMRF { bucket: "photos".to_string(), object: object.to_string(), ..Default::default() };
    let (entries, backlog) = tokio::sync::mpsc::channel(4);
    let (sender, mut encoded) = tokio::sync::mpsc::channel(4);
    for object in ["a", "b"] {
        entries.send(entry(object)).await.unwrap();
    }
    drop(entries);
    encode_mrf_entries(backlog, sender).await;
    let (first, second) = (encoded.recv().await.expect("the first entry"), encoded.recv().await.expect("the second entry"));
    assert!(encoded.recv().await.is_none());
    assert!(first.len() > second.len(), "the types are sent once, with the first entry");
    let stream = [first, second].concat();
    let mut decoder = s3lite_rpc_client::gob::new_decoder(stream.as_slice());
    let decoded: Vec<admin_types::ReplicationMRF> = (0..2).map(|_| decoder.decode_value().expect("an entry")).collect();
    assert_eq!(decoded.iter().map(|decoded| decoded.object.as_str()).collect::<Vec<_>>(), ["a", "b"]);

    let (entries, backlog) = tokio::sync::mpsc::channel(4);
    let (sender, gone) = tokio::sync::mpsc::channel(4);
    drop(gone);
    entries.send(entry("c")).await.unwrap();
    entries.send(entry("d")).await.unwrap();
    encode_mrf_entries(backlog, sender).await;
    assert!(entries.is_closed(), "the backlog is dropped with the reader that is gone");
}
