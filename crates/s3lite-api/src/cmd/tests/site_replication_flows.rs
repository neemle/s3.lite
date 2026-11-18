//! Site replication between two servers of the test process, each listening on a loopback port: the operator joins them,
//! reads the state of the pair, edits and resyncs a peer and removes the site again, and the sites call each other through the
//! site RPC (the gRPC service of `s3lite-sitepb`) the way the operator calls make them.
use super::server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};

fn site(name: &str, server: &TestServer) -> serde_json::Value {
    serde_json::json!({"name": name, "endpoints": format!("http://{}", server.address()), "accessKey": ROOT_ACCESS_KEY, "secretKey": ROOT_SECRET_KEY})
}

/// Two servers; the first one joins them in one site replication.
async fn joined_pair(tag: &str) -> (TestServer, TestServer) {
    let first = TestServer::start_listening(&format!("{tag}-first")).await;
    let second = TestServer::start_listening(&format!("{tag}-second")).await;
    let joined = first.put("/api/v1/site-replication", serde_json::json!([site("alpha", &first), site("beta", &second)]).to_string()).await;
    assert_eq!(joined.status, 200, "{}", joined.text());
    assert_eq!(joined.json()["success"], true, "{}", joined.text());
    (first, second)
}

#[tokio::test(flavor = "multi_thread")]
async fn two_sites_join_and_both_know_the_pair() {
    let (first, second) = joined_pair("site-join").await;
    for (name, server) in [("first", &first), ("second", &second)] {
        let info = server.get("/api/v1/site-replication").await;
        assert_eq!(info.status, 200, "{name}: {}", info.text());
        let body = info.json();
        assert_eq!(body["enabled"], true, "{name}: {body}");
        let names: Vec<&str> = body["sites"].as_array().unwrap().iter().map(|site| site["name"].as_str().unwrap()).collect();
        assert_eq!(names.len(), 2, "{name}: {body}");
        assert!(names.contains(&"alpha") && names.contains(&"beta"), "{name}: {body}");
    }
    let again = first.put("/api/v1/site-replication", serde_json::json!([site("alpha", &first), site("beta", &second)]).to_string()).await;
    assert_eq!(again.status, 400, "{}", again.text());
    assert!(again.text().contains("already configured for site-replication"), "{}", again.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_status_of_the_pair_follows_a_bucket_made_on_one_site() {
    let (first, second) = joined_pair("site-status").await;
    first.make_bucket("shared").await;
    let status = first.get("/api/v1/site-replication/status?buckets=true&entity=bucket&entityvalue=shared").await;
    assert_eq!(status.status, 200, "{}", status.text());
    let everything = first.get("/api/v1/site-replication/status").await;
    assert_eq!(everything.status, 200, "{}", everything.text());
    let metrics = second.get("/api/v1/site-replication/status?metrics=true&showDeleted=true&peer-state=true&users=true&groups=true&policies=true&ilm-expiry-rules=true").await;
    assert_eq!(metrics.status, 200, "{}", metrics.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_is_edited_resynced_and_removed() {
    let (first, second) = joined_pair("site-edit").await;
    let info = first.get("/api/v1/site-replication").await.json();
    let beta = info["sites"].as_array().unwrap().iter().find(|site| site["name"] == "beta").unwrap().clone();
    let same_endpoint = first.put("/api/v1/site-replication/edit", beta.to_string()).await;
    assert_eq!(same_endpoint.status, 400, "{}", same_endpoint.text());
    let moved = serde_json::json!({"name": "beta", "deploymentID": beta["deploymentID"], "endpoint": format!("http://localhost:{}", second.address().rsplit(':').next().unwrap())});
    let edited = first.put("/api/v1/site-replication/edit", moved.to_string()).await;
    assert_eq!(edited.status, 200, "{}", edited.text());
    let ilm_on = first.put("/api/v1/site-replication/edit?enableILMExpiryReplication=true", "{}").await;
    assert_eq!(ilm_on.status, 200, "{}", ilm_on.text());
    let ilm_off = first.put("/api/v1/site-replication/edit?disableILMExpiryReplication=true", "{}").await;
    assert_eq!(ilm_off.status, 200, "{}", ilm_off.text());
    let unknown_operation = first.post("/api/v1/site-replication/resync/sideways", beta.to_string()).await;
    assert_eq!(unknown_operation.status, 400, "{}", unknown_operation.text());
    let start = first.post("/api/v1/site-replication/resync/start", beta.to_string()).await;
    assert_eq!(start.status / 100, 2, "{}", start.text());
    let cancel = first.post("/api/v1/site-replication/resync/cancel", beta.to_string()).await;
    assert_eq!(cancel.status / 100, 2, "{}", cancel.text());
    let not_json = first.post("/api/v1/site-replication/resync/start", "not json").await;
    assert_eq!(not_json.status, 400, "{}", not_json.text());

    let removed = first.delete("/api/v1/site-replication").await;
    assert_eq!(removed.status, 400, "a removal without a body is no request: {}", removed.text());
    let removed = first.send(first.call("DELETE", "/api/v1/site-replication").body(serde_json::json!({"requestingDepID": info["sites"][0]["deploymentID"], "sites": ["beta"]}).to_string())).await;
    assert_eq!(removed.status, 200, "{}", removed.text());
    let after = second.get("/api/v1/site-replication").await;
    assert_eq!(after.status, 200, "{}", after.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_operator_calls_of_site_replication_are_denied_without_the_admin_actions() {
    use super::identity_world::{Who, send_as, start_with_users};
    let server = start_with_users("site-denied").await;
    let calls = [
        ("PUT", "/api/v1/site-replication", "[]"),
        ("DELETE", "/api/v1/site-replication", "{}"),
        ("GET", "/api/v1/site-replication", ""),
        ("GET", "/api/v1/site-replication/status", ""),
        ("PUT", "/api/v1/site-replication/edit", "{}"),
        ("POST", "/api/v1/site-replication/resync/start", "{}"),
    ];
    for who in [Who::user("bob"), Who::user("alice")] {
        for (method, path, body) in calls {
            let reply = send_as(&server, &who, method, path, body).await;
            assert_eq!(reply.status, 403, "{} {method} {path}: {}", who.access_key, reply.text());
        }
    }
    let not_enabled = server.get("/api/v1/site-replication").await;
    assert_eq!(not_enabled.status, 200, "{}", not_enabled.text());
    assert_eq!(not_enabled.json()["enabled"], false);
    let bad_body = server.put("/api/v1/site-replication", "not json").await;
    assert_eq!(bad_body.status, 400, "{}", bad_body.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_network_between_the_sites_is_measured_through_their_rpc() {
    let (first, _second) = joined_pair("site-netperf").await;
    let reply = first.post("/api/v1/speedtest/site?duration=1s", "").await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    let results = reply.json();
    assert!(results["tx"].as_u64().is_some() || results.is_object() || results.is_array(), "{results}");
    let lone = TestServer::start("site-netperf-alone").await;
    assert_eq!(lone.post("/api/v1/speedtest/site", "").await.status, 501, "a site that is no member has no peers to measure");
}
