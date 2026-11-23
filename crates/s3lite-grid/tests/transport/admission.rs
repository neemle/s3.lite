//! Who is let in: requests the validator refuses, requests that cannot be upgraded, peers that give up half way and
//! peers whose clock is ahead.
use anyhow::anyhow;
use crate::support::{ConnectAs, RawPeer, ServerUnderTest};
use s3lite_grid::internal::grid::{HttpRequest, UpgradeFn, dummy_request_validate};
use base64::Engine as _;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

fn upgrade_request_of(address: &str, upgrade: Option<UpgradeFn>) -> HttpRequest {
    let header: HashMap<String, String> = [
        ("upgrade", "websocket"),
        ("connection", "Upgrade"),
        ("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ=="),
        ("sec-websocket-version", "13"),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_string(), value.to_string()))
    .collect();
    HttpRequest {
        method: "GET".into(),
        url: "/minio/grid/v1".into(),
        remote_addr: "127.0.0.1:1".into(),
        header,
        ctx: Ctx::background(),
        proto_major: 1,
        proto_minor: 1,
        host: address.into(),
        upgrade: parking_lot::Mutex::new(upgrade),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn requests_the_validator_refuses_or_the_server_cannot_upgrade_are_answered_with_a_status() {
    let sut = ServerUnderTest::start().await;
    let refusing = sut.manager.handler(Arc::new(|_request: &HttpRequest| Err(anyhow::anyhow!("not from this address"))));
    assert_eq!(refusing(upgrade_request_of(&sut.address, None)).await.status, 403);
    // a valid upgrade request of a server that has no way to take the connection over
    let accepting = sut.manager.handler(Arc::new(dummy_request_validate));
    assert_eq!(accepting(upgrade_request_of(&sut.address, None)).await.status, 426);
    // a request that is no upgrade at all keeps the status of the handshake check
    let mut plain = upgrade_request_of(&sut.address, None);
    plain.method = "POST".into();
    assert_eq!(accepting(plain).await.status, 405);
    sut.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_peer_that_goes_away_before_it_connects_is_not_an_error() {
    let sut = ServerUnderTest::start().await;
    drop(RawPeer::upgraded(&sut).await);
    // and the next peer is served as usual
    let peer = RawPeer::connect(&sut).await;
    assert!(peer.response.accepted);
    sut.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_clock_ahead_is_fine_for_a_minute_and_refused_after_five() {
    let sut = ServerUnderTest::start().await;
    let mut ahead = ConnectAs::peer(&sut);
    ahead.time = SystemTime::now() + Duration::from_secs(60);
    assert!(RawPeer::connect_as(&sut, ahead).await.response.accepted);
    let mut far_ahead = ConnectAs::peer(&sut);
    far_ahead.time = SystemTime::now() + Duration::from_secs(600);
    let refused = RawPeer::connect_as(&sut, far_ahead).await;
    assert!(!refused.response.accepted);
    assert!(refused.response.rejected_reason.contains("time difference too large"), "{}", refused.response.rejected_reason);
    sut.stop();
}
