//! `peerRESTClient` over REST: request shape, auth, the not-reachable mapping and the closed / offline states.
use crate::common::*;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid;
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_proto::cmd::*;

fn peer(srv_host: &str) -> PeerRESTClient {
    common_env();
    new_peer_rest_client(&s3lite_kernel::domain::kernel::net::must_parse_host(srv_host), "", rpc_host())
}

fn common_env() {
    env();
}

fn gctx() -> grid::Ctx {
    grid::Ctx::from(Ctx::background().to_token())
}

#[tokio::test]
async fn commit_binary_is_a_post_to_the_versioned_peer_route_with_the_node_token() {
    let server = FakeServer::start(|_| Reply::ok(b"")).await;
    let c = peer(&server.host());

    c.commit_binary(&gctx()).await.unwrap();

    let calls = server.calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0].method, "POST");
    assert_eq!(calls[0].path, format!("{PEER_REST_PATH}{PEER_REST_METHOD_COMMIT_BINARY}"));
    assert_eq!(
        (PEER_REST_VERSION, PEER_REST_METHOD_COMMIT_BINARY),
        ("v39", "/commitbinary"),
        "the wire version of the route"
    );
    assert_eq!(
        calls[0].headers.get("authorization").map(String::as_str),
        Some(&*format!("Bearer {TOKEN}"))
    );
}

#[tokio::test]
async fn start_profiling_carries_the_profiler_as_a_query_key() {
    let server = FakeServer::start(|_| Reply::ok(b"")).await;
    let c = peer(&server.host());

    c.start_profiling(&gctx(), "cpu,mem").await.unwrap();

    assert_eq!(
        server.calls()[0].query.get(PEER_REST_PROFILER).map(String::as_str),
        Some("cpu,mem")
    );
}

#[tokio::test]
async fn verify_binary_sends_url_hex_sum_release_info_and_the_body() {
    let server = FakeServer::start(|_| Reply::ok(b"")).await;
    let c = peer(&server.host());
    let u = s3lite_urlkit::parse_text("https://dl.example.test/s3lite").unwrap();
    let body = s3lite_http::internal::rest::RequestBody::Buffer(bytes::Bytes::from_static(b"binary-bytes"));

    c.verify_binary(&gctx(), &BinaryRelease { url: &u, sha256_sum: &[0xab, 0xcd], release_info: "release-1" }, body)
        .await
        .unwrap();

    let request = &server.calls()[0];
    assert_eq!(
        request.query.get(PEER_RESTURL).map(String::as_str),
        Some("https://dl.example.test/s3lite")
    );
    assert_eq!(request.query.get(PEER_REST_SHA256_SUM).map(String::as_str), Some("abcd"));
    assert_eq!(
        request.query.get(PEER_REST_RELEASE_INFO).map(String::as_str),
        Some("release-1")
    );
    assert_eq!(request.body, b"binary-bytes");
}

#[tokio::test]
async fn a_server_error_text_is_returned_as_the_error() {
    let server = FakeServer::start(|_| Reply::status(500, "unable to commit")).await;
    let c = peer(&server.host());

    let error = c.commit_binary(&gctx()).await.unwrap_err();

    assert!(error.to_string().contains("unable to commit"), "{error}");
}

#[tokio::test]
async fn a_refused_connection_is_reported_as_peer_not_reachable() {
    let c = peer(&dead_addr().to_string());

    let error = c.commit_binary(&gctx()).await.unwrap_err();

    assert_eq!(error.to_string(), PeerReachError::PeerNotReachable.to_string());
}

#[tokio::test]
async fn a_missing_client_is_not_reachable_either() {
    let error = PeerRESTClient::call_with_context_opt(None, &gctx(), PEER_REST_METHOD_HEALTH, PeerRequest::empty())
        .await
        .err()
        .unwrap();

    assert_eq!(error.to_string(), PeerReachError::PeerNotReachable.to_string());
}

#[tokio::test]
async fn without_a_grid_host_the_peer_is_offline_and_grid_calls_are_skipped() {
    let server = FakeServer::start(|_| Reply::ok(b"")).await;
    let c = peer(&server.host());

    assert!(!c.is_online(), "no grid connection object: offline, whatever REST says");
    c.reload_pool_meta(&gctx()).await.unwrap();
    c.stop_rebalance(&gctx()).await.unwrap();
    c.delete_upload_id(&gctx(), "up-1").await.unwrap();
    c.load_rebalance_meta(&gctx(), true).await.unwrap();
    assert!(
        server.calls().is_empty(),
        "the state-changing grid calls are no-ops while the grid is not up"
    );
}

#[tokio::test]
async fn close_marks_the_rest_client_closed() {
    let server = FakeServer::start(|_| Reply::ok(b"")).await;
    let c = peer(&server.host());

    c.close().unwrap();

    let error = c.commit_binary(&gctx()).await.unwrap_err();
    assert!(error.to_string().contains("rest client is closed"), "{error}");
    assert!(server.calls().is_empty());
}

#[test]
fn the_string_of_a_peer_is_its_host() {
    let c = peer("127.0.0.1:9");
    assert_eq!(c.string(), "127.0.0.1:9");
}
