//! The pool calls of the admin API: listing and status of the pools, decommission and rebalance, on a server with two pools
//! and on a server with one.
use super::server::TestServer;

#[tokio::test(flavor = "multi_thread")]
async fn a_single_pool_cannot_be_decommissioned_or_rebalanced() {
    let server = TestServer::start("pools-single").await;
    let decommission = server.post("/api/v1/pools/0/decommission?by-id=true", "").await;
    assert_eq!(decommission.status, 501, "{}", decommission.text());
    let rebalance = server.post("/api/v1/rebalance", "").await;
    assert_eq!(rebalance.status, 501, "{}", rebalance.text());
    assert_eq!(server.get("/api/v1/rebalance").await.status, 404);
    let stop = server.delete("/api/v1/rebalance").await;
    assert_eq!(stop.status, 200, "{}", stop.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_pools_of_a_server_are_listed_and_named_by_index() {
    let server = TestServer::start_pools("pools-list", 2).await;
    let listed = server.get("/api/v1/pools").await;
    assert_eq!(listed.status, 200, "{}", listed.text());
    let pools = listed.json();
    assert_eq!(pools.as_array().map(Vec::len), Some(2), "{pools}");
    assert!(pools[1]["cmdline"].as_str().is_some_and(|cmdline| !cmdline.is_empty()), "{pools}");
    let by_index = server.get("/api/v1/pools/1?by-id=true").await;
    assert_eq!(by_index.status, 200, "{}", by_index.text());
    assert_eq!(by_index.json()["id"], 1);
    for path in ["/api/v1/pools/7?by-id=true", "/api/v1/pools/x?by-id=true", "/api/v1/pools/nothing"] {
        let unknown = server.get(path).await;
        assert_eq!(unknown.status, 400, "{path}: {}", unknown.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pool_is_decommissioned_and_the_decommission_is_canceled() {
    let server = TestServer::start_pools("pools-decommission", 2).await;
    server.make_bucket("docs").await;
    server.put_object("docs", "a.txt", b"payload").await;
    let mut seen = Vec::new();
    for path in ["/api/v1/pools/9/decommission?by-id=true", "/api/v1/pools/x/decommission?by-id=true", "/api/v1/pools/nothing/decommission"] {
        seen.push((path, "POST", server.post(path, "").await.status));
    }
    seen.push(("/api/v1/pools/9/decommission?by-id=true", "DELETE", server.delete("/api/v1/pools/9/decommission?by-id=true").await.status));
    let decommission = "/api/v1/pools/0/decommission?by-id=true";
    seen.push((decommission, "POST", server.post(decommission, "").await.status));
    seen.push(("/api/v1/pools/0?by-id=true", "GET", server.get("/api/v1/pools/0?by-id=true").await.status));
    seen.push((decommission, "POST", server.post(decommission, "").await.status));
    seen.push((decommission, "DELETE", server.delete(decommission).await.status));
    let expected = [
        ("/api/v1/pools/9/decommission?by-id=true", "POST", 400),
        ("/api/v1/pools/x/decommission?by-id=true", "POST", 400),
        ("/api/v1/pools/nothing/decommission", "POST", 400),
        ("/api/v1/pools/9/decommission?by-id=true", "DELETE", 400),
        (decommission, "POST", 200),
        ("/api/v1/pools/0?by-id=true", "GET", 200),
        (decommission, "POST", 400),
        (decommission, "DELETE", 200),
    ];
    // one call after the other, so that a failure names the call whose answer differs
    assert_eq!(seen.len(), expected.len(), "{seen:?}");
    for (step, (got, want)) in seen.iter().zip(expected).enumerate() {
        assert_eq!(*got, want, "call {step} of {seen:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rebalance_is_started_reported_and_stopped() {
    let server = TestServer::start_pools("pools-rebalance", 2).await;
    server.make_bucket("docs").await;
    let not_started = server.get("/api/v1/rebalance").await;
    assert_eq!(not_started.status, 404, "{}", not_started.text());
    let started = server.post("/api/v1/rebalance", "").await;
    assert_eq!(started.status, 200, "{}", started.text());
    assert!(started.json()["id"].as_str().is_some_and(|id| !id.is_empty()));
    let status = server.get("/api/v1/rebalance").await;
    assert_eq!(status.status, 200, "{}", status.text());
    let again = server.post("/api/v1/rebalance", "").await;
    assert_eq!(again.status, 200, "{}", again.text());
    let stopped = server.delete("/api/v1/rebalance").await;
    assert_eq!(stopped.status, 200, "{}", stopped.text());
}
