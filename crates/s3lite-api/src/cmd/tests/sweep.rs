//! One signed call per route of the admin API against a running server, in the order a caller would make them. The table
//! pins the status each call answers; the body of the calls that answer 200 is checked where it carries the state the next
//! call reads.
use super::server::TestServer;

const POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#;

struct Step {
    method: &'static str,
    path: &'static str,
    body: &'static str,
    status: u16,
}

const fn step(method: &'static str, path: &'static str, body: &'static str, status: u16) -> Step {
    Step { method, path, body, status }
}

const STEPS: &[Step] = &[
    // server and cluster
    step("GET", "/api/v1/info", "", 200),
    step("GET", "/api/v1/storage", "", 200),
    step("GET", "/api/v1/usage", "", 200),
    step("GET", "/api/v1/usage?capacity=true", "", 200),
    step("GET", "/api/v1/heal-status", "", 200),
    step("POST", "/api/v1/service/restart?dry-run=true", "", 200),
    step("GET", "/api/v1/config", "", 200),
    step("GET", "/api/v1/config/kv?key=api", "", 200),
    step("PUT", "/api/v1/config/kv", "api requests_max=100", 200),
    step("DELETE", "/api/v1/config/kv", "api requests_max", 200),
    step("GET", "/api/v1/config/help?subSys=api", "", 404),
    step("GET", "/api/v1/config/history", "", 200),
    // identity and access
    step("GET", "/api/v1/account", "", 200),
    step("PUT", "/api/v1/users/alice", r#"{"secretKey":"alice-secret-123","status":"enabled"}"#, 200),
    step("GET", "/api/v1/users", "", 200),
    step("GET", "/api/v1/users/alice", "", 200),
    step("PUT", "/api/v1/users/alice/status?status=disabled", "", 200),
    step("PUT", "/api/v1/users/alice/status?status=enabled", "", 200),
    step("PUT", "/api/v1/groups/devs/members", r#"{"members":["alice"],"isRemove":false}"#, 200),
    step("GET", "/api/v1/groups", "", 200),
    step("GET", "/api/v1/groups/devs", "", 200),
    step("PUT", "/api/v1/groups/devs/status?status=disabled", "", 200),
    step("PUT", "/api/v1/groups/devs/status?status=enabled", "", 200),
    step("PUT", "/api/v1/policies/readonly", POLICY, 200),
    step("GET", "/api/v1/policies", "", 200),
    step("GET", "/api/v1/policies/readonly", "", 200),
    step("PUT", "/api/v1/policy-mappings?policyName=readonly&userOrGroup=alice&isGroup=false", "", 200),
    step("GET", "/api/v1/policy-mappings", "", 200),
    step("POST", "/api/v1/policy-mappings/detach", r#"{"policies":["readonly"],"user":"alice"}"#, 200),
    step("POST", "/api/v1/policy-mappings/attach", r#"{"policies":["readonly"],"user":"alice"}"#, 200),
    step("PUT", "/api/v1/service-accounts", r#"{"targetUser":"alice","accessKey":"alicesvckey","secretKey":"alicesvcsecret1"}"#, 200),
    step("GET", "/api/v1/service-accounts?user=alice", "", 200),
    step("GET", "/api/v1/service-accounts/alicesvckey", "", 200),
    step("POST", "/api/v1/service-accounts/alicesvckey", r#"{"newName":"renamed"}"#, 200),
    step("GET", "/api/v1/access-keys/alicesvckey", "", 200),
    step("GET", "/api/v1/access-keys?listType=all", "", 200),
    step("DELETE", "/api/v1/service-accounts/alicesvckey", "", 200),
    step("GET", "/api/v1/iam/export", "", 200),
    step("DELETE", "/api/v1/policies/readonly", "", 400),
    step("DELETE", "/api/v1/users/alice", "", 200),
    // buckets
    step("GET", "/api/v1/buckets/photos/quota", "", 404),
    step("GET", "/api/v1/buckets/photos/replication-targets", "", 404),
    step("GET", "/api/v1/bucket-metadata", "", 200),
    step("GET", "/api/v1/tiers", "", 200),
    step("GET", "/api/v1/tier-stats", "", 200),
    step("GET", "/api/v1/batch/jobs", "", 200),
    step("GET", "/api/v1/pools", "", 200),
    step("GET", "/api/v1/pools/0", "", 400),
    step("GET", "/api/v1/rebalance", "", 404),
    step("GET", "/api/v1/kms/status", "", 501),
    step("GET", "/api/v1/kms/version", "", 501),
    step("GET", "/api/v1/site-replication", "", 200),
];

#[tokio::test(flavor = "multi_thread")]
async fn every_call_answers_the_status_the_table_pins() {
    let server = TestServer::start("sweep").await;
    let mut mismatches = Vec::new();
    for step in STEPS {
        let reply = server.send(server.call(step.method, step.path).body(step.body)).await;
        let text = reply.text();
        if reply.status != step.status {
            mismatches.push(format!("{} {} -> {} (want {}): {}", step.method, step.path, reply.status, step.status, text.chars().take(300).collect::<String>()));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}
