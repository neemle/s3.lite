//! The operator calls of site replication at their edges: a body larger than the limit of the calls, and the status of a pair
//! that replicates the ILM expiry rules (the status reports their statistics only then).
use super::server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};

fn site(name: &str, server: &TestServer) -> serde_json::Value {
    serde_json::json!({"name": name, "endpoints": format!("http://{}", server.address()), "accessKey": ROOT_ACCESS_KEY, "secretKey": ROOT_SECRET_KEY})
}

#[tokio::test(flavor = "multi_thread")]
async fn a_body_larger_than_the_limit_of_the_operator_calls_is_refused() {
    let server = TestServer::start("site-large-body").await;
    let too_large = "x".repeat((4 << 20) + 1);
    for (method, path) in [("PUT", "/api/v1/site-replication"), ("PUT", "/api/v1/site-replication/edit"), ("POST", "/api/v1/site-replication/resync/start")] {
        let reply = server.send(server.call(method, path).body(too_large.clone())).await;
        assert_eq!(reply.status, 400, "{method} {path}: {}", reply.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_status_of_a_pair_that_replicates_the_ilm_expiry_rules_reports_their_statistics() {
    let first = TestServer::start_listening("site-ilm-first").await;
    let second = TestServer::start_listening("site-ilm-second").await;
    let joined = first.put("/api/v1/site-replication?replicateILMExpiry=true", serde_json::json!([site("alpha", &first), site("beta", &second)]).to_string()).await;
    assert_eq!(joined.status, 200, "{}", joined.text());
    let status = first.get("/api/v1/site-replication/status?ilm-expiry-rules=true").await;
    assert_eq!(status.status, 200, "{}", status.text());
    assert!(!status.json()["ILMExpiryStats"].is_null(), "the statistics are named when a site replicates the rules: {}", status.text());
    let without = first.put("/api/v1/site-replication/edit?disableILMExpiryReplication=true", "{}").await;
    assert_eq!(without.status, 200, "{}", without.text());
}
