//! `peerRESTClient` over REST: request shape, auth, the not-reachable mapping and the closed / offline states.
use crate::common::*;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid;
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_proto::cmd::*;

fn peer(srv_host: &str) -> peerRESTClient {
    common_env();
    newPeerRESTClient(&s3lite_kernel::domain::kernel::net::MustParseHost(srv_host), "", rpc_host())
}

fn common_env() {
    env();
}

fn gctx() -> grid::Ctx {
    grid::Ctx::from(Ctx::background().to_token())
}

#[tokio::test]
async fn commit_binary_is_a_post_to_the_versioned_peer_route_with_the_node_token() {
    let srv = FakeServer::start(|_| Reply::ok(b"")).await;
    let c = peer(&srv.host());

    c.CommitBinary(&gctx()).await.unwrap();

    let calls = srv.calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0].method, "POST");
    assert_eq!(calls[0].path, format!("{peerRESTPath}{peerRESTMethodCommitBinary}"));
    assert_eq!(
        (peerRESTVersion, peerRESTMethodCommitBinary),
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
    let srv = FakeServer::start(|_| Reply::ok(b"")).await;
    let c = peer(&srv.host());

    c.StartProfiling(&gctx(), "cpu,mem").await.unwrap();

    assert_eq!(
        srv.calls()[0].query.get(peerRESTProfiler).map(String::as_str),
        Some("cpu,mem")
    );
}

#[tokio::test]
async fn verify_binary_sends_url_hex_sum_release_info_and_the_body() {
    let srv = FakeServer::start(|_| Reply::ok(b"")).await;
    let c = peer(&srv.host());
    let u = s3lite_urlkit::Parse("https://dl.example.test/s3lite").unwrap();
    let body = s3lite_http::internal::rest::RequestBody::Buffer(bytes::Bytes::from_static(b"binary-bytes"));

    c.VerifyBinary(&gctx(), &u, &[0xab, 0xcd], "release-1", body)
        .await
        .unwrap();

    let req = &srv.calls()[0];
    assert_eq!(
        req.query.get(peerRESTURL).map(String::as_str),
        Some("https://dl.example.test/s3lite")
    );
    assert_eq!(req.query.get(peerRESTSha256Sum).map(String::as_str), Some("abcd"));
    assert_eq!(
        req.query.get(peerRESTReleaseInfo).map(String::as_str),
        Some("release-1")
    );
    assert_eq!(req.body, b"binary-bytes");
}

#[tokio::test]
async fn a_server_error_text_is_returned_as_the_error() {
    let srv = FakeServer::start(|_| Reply::status(500, "unable to commit")).await;
    let c = peer(&srv.host());

    let err = c.CommitBinary(&gctx()).await.unwrap_err();

    assert!(err.to_string().contains("unable to commit"), "{err}");
}

#[tokio::test]
async fn a_refused_connection_is_reported_as_peer_not_reachable() {
    let c = peer(&dead_addr().to_string());

    let err = c.CommitBinary(&gctx()).await.unwrap_err();

    assert_eq!(err.to_string(), PeerReachError::PeerNotReachable.to_string());
}

#[tokio::test]
async fn a_missing_client_is_not_reachable_either() {
    let err = peerRESTClient::callWithContextOpt(None, &gctx(), peerRESTMethodHealth, PeerRequest { values: None, body: None, length: -1 })
        .await
        .err()
        .unwrap();

    assert_eq!(err.to_string(), PeerReachError::PeerNotReachable.to_string());
}

#[tokio::test]
async fn without_a_grid_host_the_peer_is_offline_and_grid_calls_are_skipped() {
    let srv = FakeServer::start(|_| Reply::ok(b"")).await;
    let c = peer(&srv.host());

    assert!(!c.IsOnline(), "no grid connection object: offline, whatever REST says");
    c.ReloadPoolMeta(&gctx()).await.unwrap();
    c.StopRebalance(&gctx()).await.unwrap();
    c.DeleteUploadID(&gctx(), "up-1").await.unwrap();
    c.LoadRebalanceMeta(&gctx(), true).await.unwrap();
    assert!(
        srv.calls().is_empty(),
        "the state-changing grid calls are no-ops while the grid is not up"
    );
}

#[tokio::test]
async fn close_marks_the_rest_client_closed() {
    let srv = FakeServer::start(|_| Reply::ok(b"")).await;
    let c = peer(&srv.host());

    c.Close().unwrap();

    let err = c.CommitBinary(&gctx()).await.unwrap_err();
    assert!(err.to_string().contains("rest client is closed"), "{err}");
    assert!(srv.calls().is_empty());
}

#[test]
fn the_string_of_a_peer_is_its_host() {
    let c = peer("127.0.0.1:9");
    assert_eq!(c.String(), "127.0.0.1:9");
}
