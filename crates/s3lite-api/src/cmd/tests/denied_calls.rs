//! A user without any policy gets AccessDenied from every call that is not about the user's own account, and a call that
//! is not signed, or signed wrongly, never reaches a handler.
use super::server::TestServer;

const BOB: &str = "bobbobbob";
const BOB_SECRET: &str = "bob-secret-1234";

/// Calls the user must be denied (a method, a path and a body each).
const DENIED: &[(&str, &str, &str)] = &[
    ("GET", "/api/v1/info", ""),
    ("GET", "/api/v1/storage", ""),
    ("GET", "/api/v1/usage", ""),
    ("GET", "/api/v1/heal-status", ""),
    ("POST", "/api/v1/service/restart", ""),
    ("GET", "/api/v1/config", ""),
    ("PUT", "/api/v1/config", "api requests_max=1"),
    ("GET", "/api/v1/config/kv?key=api", ""),
    ("PUT", "/api/v1/config/kv", "api requests_max=1"),
    ("DELETE", "/api/v1/config/kv", "api requests_max"),
    ("GET", "/api/v1/config/help?subSys=api&key=", ""),
    ("GET", "/api/v1/config/history", ""),
    ("PUT", "/api/v1/config/history/some-id", ""),
    ("DELETE", "/api/v1/config/history/some-id", ""),
    ("GET", "/api/v1/users", ""),
    ("GET", "/api/v1/users/alice", ""),
    ("PUT", "/api/v1/users/alice", r#"{"secretKey":"alice-secret-123","status":"enabled"}"#),
    ("PUT", "/api/v1/users/alice/status?status=disabled", ""),
    ("DELETE", "/api/v1/users/alice", ""),
    ("GET", "/api/v1/groups", ""),
    ("GET", "/api/v1/groups/devs", ""),
    ("PUT", "/api/v1/groups/devs/members", r#"{"members":["bob"]}"#),
    ("PUT", "/api/v1/groups/devs/status?status=disabled", ""),
    ("GET", "/api/v1/policies", ""),
    ("GET", "/api/v1/policies/readonly", ""),
    ("PUT", "/api/v1/policies/readonly", "{}"),
    ("DELETE", "/api/v1/policies/readonly", ""),
    ("PUT", "/api/v1/policy-mappings?policyName=readonly&userOrGroup=bob&isGroup=false", ""),
    ("GET", "/api/v1/policy-mappings", ""),
    ("POST", "/api/v1/policy-mappings/attach", r#"{"policies":["readonly"],"user":"bob"}"#),
    ("GET", "/api/v1/service-accounts?user=alice", ""),
    ("GET", "/api/v1/iam/export", ""),
    ("PUT", "/api/v1/iam/import", ""),
    ("GET", "/api/v1/buckets/photos/quota", ""),
    ("PUT", "/api/v1/buckets/photos/quota", r#"{"quota":1,"quotatype":"hard"}"#),
    ("GET", "/api/v1/buckets/photos/replication-targets", ""),
    ("PUT", "/api/v1/buckets/photos/replication-targets", "{}"),
    ("DELETE", "/api/v1/buckets/photos/replication-targets?arn=a", ""),
    ("POST", "/api/v1/buckets/photos/replication/diff", ""),
    ("GET", "/api/v1/buckets/photos/replication/mrf", ""),
    ("GET", "/api/v1/bucket-metadata", ""),
    ("PUT", "/api/v1/bucket-metadata", ""),
    ("GET", "/api/v1/tiers", ""),
    ("PUT", "/api/v1/tiers", "{}"),
    ("POST", "/api/v1/tiers/cold", "{}"),
    ("DELETE", "/api/v1/tiers/cold", ""),
    ("GET", "/api/v1/tiers/cold/verify", ""),
    ("GET", "/api/v1/tier-stats", ""),
    ("POST", "/api/v1/batch/jobs", ""),
    ("GET", "/api/v1/batch/jobs", ""),
    ("GET", "/api/v1/batch/jobs/job1", ""),
    ("GET", "/api/v1/batch/jobs/job1/status", ""),
    ("DELETE", "/api/v1/batch/jobs/job1", ""),
    ("GET", "/api/v1/pools", ""),
    ("GET", "/api/v1/pools/0", ""),
    ("POST", "/api/v1/pools/0/decommission", ""),
    ("DELETE", "/api/v1/pools/0/decommission", ""),
    ("POST", "/api/v1/rebalance", ""),
    ("GET", "/api/v1/rebalance", ""),
    ("DELETE", "/api/v1/rebalance", ""),
    ("GET", "/api/v1/kms/status", ""),
    ("GET", "/api/v1/kms/keys", ""),
    ("GET", "/api/v1/site-replication", ""),
    ("GET", "/api/v1/site-replication/status", ""),
    ("DELETE", "/api/v1/site-replication", "{}"),
];

async fn server_with_bob(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    let created = server.put("/api/v1/users/bobbobbob", format!(r#"{{"secretKey":"{BOB_SECRET}","status":"enabled"}}"#)).await;
    assert_eq!(created.status, 200, "{}", created.text());
    server
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_without_policies_is_denied_every_administrative_call() {
    let server = server_with_bob("denied").await;
    let mut wrong = Vec::new();
    for (method, path, body) in DENIED {
        let reply = server.send(server.call(method, path).body(*body).as_user(BOB, BOB_SECRET)).await;
        if reply.status != 403 {
            wrong.push(format!("{method} {path}: {} {}", reply.status, reply.text()));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_may_read_the_own_account_and_change_the_own_password() {
    let server = server_with_bob("denied-self").await;
    let account = server.send(server.call("GET", "/api/v1/account").as_user(BOB, BOB_SECRET)).await;
    assert_eq!(account.status, 200, "{}", account.text());
    assert_eq!(account.json()["AccountName"], BOB);
    let keys = server.send(server.call("GET", "/api/v1/access-keys?listType=all").as_user(BOB, BOB_SECRET)).await;
    assert_eq!(keys.status, 200, "{}", keys.text());
    assert_eq!(keys.json().as_object().map(|listed| listed.keys().cloned().collect::<Vec<_>>()), Some(vec![BOB.to_string()]), "the user lists the own keys only");
    let change = || server.call("PUT", "/api/v1/users/bobbobbob").body(r#"{"secretKey":"bob-new-secret-9","status":"enabled"}"#).as_user(BOB, BOB_SECRET);
    let own_denied = server.send(server.call("GET", "/api/v1/users/bobbobbob").as_user(BOB, BOB_SECRET)).await;
    assert_eq!(own_denied.status, 403, "a user that no policy covers reads nothing of the own user: {}", own_denied.text());
    let refused = server.send(change()).await;
    assert_eq!(refused.status, 403, "a user that no policy covers changes nothing, not even the own password: {}", refused.text());
    assert_eq!(server.put("/api/v1/policy-mappings?policyName=readonly&userOrGroup=bobbobbob&isGroup=false", "").await.status, 200);
    let own = server.send(server.call("GET", "/api/v1/users/bobbobbob").as_user(BOB, BOB_SECRET)).await;
    assert_eq!(own.status, 200, "{}", own.text());
    let password = server.send(change()).await;
    assert_eq!(password.status, 200, "{}", password.text());
    let stale = server.send(server.call("GET", "/api/v1/account").as_user(BOB, BOB_SECRET)).await;
    assert_eq!(stale.status, 403, "the old secret no longer signs");
    let own_keys = server.send(server.call("GET", "/api/v1/service-accounts").as_user(BOB, "bob-new-secret-9")).await;
    assert_eq!(own_keys.status, 200, "{}", own_keys.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_is_not_signed_or_signed_wrongly_is_refused_before_the_handler() {
    let server = server_with_bob("denied-signature").await;
    let unknown = server.send(server.call("GET", "/api/v1/info").as_user("nobody-here", "whatever-secret-1")).await;
    assert_eq!(unknown.status, 403, "{}", unknown.text());
    let wrong = server.send(server.call("GET", "/api/v1/info").as_user(BOB, "not-the-secret-0")).await;
    assert_eq!(wrong.status, 403, "{}", wrong.text());
    let anonymous = server.send(server.call("GET", "/api/v1/info").as_user("", "")).await;
    assert_eq!(anonymous.status, 403, "{}", anonymous.text());
}
