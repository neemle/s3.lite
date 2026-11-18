//! What the identity calls of the admin API refuse and why: bad names, bad bodies, missing targets, the root user, the caller
//! itself, and the access keys that are not what the call needs.
use super::server::{Reply, TestServer};

const POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#;

struct Case {
    method: &'static str,
    path: &'static str,
    body: &'static str,
    /// The status of the refusal and a part of the message the caller gets.
    refused: (u16, &'static str),
}

const fn case(method: &'static str, path: &'static str, body: &'static str, refused: (u16, &'static str)) -> Case {
    Case { method, path, body, refused }
}

async fn run(server: &TestServer, cases: &[Case]) {
    let mut wrong = Vec::new();
    for case in cases {
        let reply: Reply = server.send(server.call(case.method, case.path).body(case.body)).await;
        let message = serde_json::from_slice::<serde_json::Value>(&reply.body).ok().and_then(|body| body["error"].as_str().map(str::to_string)).unwrap_or_default();
        if reply.status != case.refused.0 || !message.contains(case.refused.1) {
            wrong.push(format!("{} {} {:.60}: {} {}", case.method, case.path, case.body, reply.status, reply.text()));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

async fn with_alice(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    assert_eq!(server.put("/api/v1/users/alice", r#"{"secretKey":"alice-secret-123","status":"enabled"}"#).await.status, 200);
    assert_eq!(server.put("/api/v1/groups/devs/members", r#"{"members":["alice"],"isRemove":false}"#).await.status, 200);
    server
}

#[tokio::test(flavor = "multi_thread")]
async fn users_are_added_updated_and_removed_by_the_rules() {
    let server = with_alice("iam-users").await;
    run(&server, &[
        case("PUT", "/api/v1/users/rootaccesskey", r#"{"secretKey":"another-secret-1","status":"enabled"}"#, (403, "same as admin")),
        case("PUT", "/api/v1/users/%20spaced", r#"{"secretKey":"another-secret-1","status":"enabled"}"#, (400, "")),
        case("PUT", "/api/v1/users/carol", "not json", (400, "")),
        case("PUT", "/api/v1/users/carol", r#"{"secretKey":"x","status":"enabled"}"#, (400, "")),
        case("GET", "/api/v1/users/nobody", "", (404, "")),
        case("DELETE", "/api/v1/users/rootaccesskey", "", (404, "does not exist")),
        case("DELETE", "/api/v1/users/nobody", "", (404, "")),
        case("PUT", "/api/v1/users/rootaccesskey/status?status=disabled", "", (400, "")),
        case("PUT", "/api/v1/users/alice/status?status=sleeping", "", (400, "")),
        case("PUT", "/api/v1/users/nobody/status?status=disabled", "", (404, "")),
    ]).await;
    assert_eq!(server.get("/api/v1/users?bucket=nosuchbucket").await.status / 100, 2, "a bucket filter lists the users of its policies");
}

#[tokio::test(flavor = "multi_thread")]
async fn groups_hold_users_and_no_temporary_or_root_credentials() {
    let server = with_alice("iam-groups").await;
    run(&server, &[
        case("GET", "/api/v1/groups/nogroup", "", (404, "")),
        case("PUT", "/api/v1/groups/devs/members", r#"{"members":["rootaccesskey"]}"#, (403, "")),
        case("PUT", "/api/v1/groups/%20devs/members", r#"{"members":["alice"]}"#, (400, "")),
        case("PUT", "/api/v1/groups/devs/members", "not json", (400, "")),
        case("PUT", "/api/v1/groups/nogroup/members", r#"{"members":["alice"],"isRemove":true}"#, (404, "")),
        case("PUT", "/api/v1/groups/devs/status?status=sleeping", "", (400, "")),
        case("PUT", "/api/v1/groups/nogroup/status?status=enabled", "", (404, "")),
    ]).await;
    assert_eq!(server.put("/api/v1/groups/devs/members", r#"{"members":["alice"],"isRemove":true}"#).await.status, 200);
    assert_eq!(server.get("/api/v1/groups/devs").await.json()["members"], serde_json::json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn policies_are_checked_before_they_are_stored() {
    let server = with_alice("iam-policies").await;
    let too_large = format!("{{\"Version\":\"2012-10-17\",\"Statement\":[],\"Id\":\"{}\"}}", "x".repeat(40 << 10));
    let large: &'static str = Box::leak(too_large.into_boxed_str());
    run(&server, &[
        case("PUT", "/api/v1/policies/%20padded", POLICY, (400, "")),
        case("PUT", "/api/v1/policies/with%2Ccomma", POLICY, (400, "")),
        case("PUT", "/api/v1/policies/empty", "", (411, "")),
        case("PUT", "/api/v1/policies/broken", "{not json", (400, "")),
        case("PUT", "/api/v1/policies/versionless", r#"{"Statement":[]}"#, (400, "")),
        case("PUT", "/api/v1/policies/huge", large, (400, "")),
        case("GET", "/api/v1/policies/nopolicy", "", (404, "")),
        case("DELETE", "/api/v1/policies/nopolicy", "", (200, "")),
        case("PUT", "/api/v1/policy-mappings?policyName=readonly&userOrGroup=nobody&isGroup=false", "", (404, "")),
        case("PUT", "/api/v1/policy-mappings?policyName=readonly&userOrGroup=nogroup&isGroup=true", "", (404, "")),
        case("PUT", "/api/v1/policy-mappings?policyName=readonly&userOrGroup=rootaccesskey&isGroup=false", "", (403, "")),
        case("PUT", "/api/v1/policy-mappings?policyName=nopolicy&userOrGroup=alice&isGroup=false", "", (404, "")),
        case("POST", "/api/v1/policy-mappings/sideways", "{}", (400, "")),
        case("POST", "/api/v1/policy-mappings/attach", "not json", (400, "")),
        case("POST", "/api/v1/policy-mappings/attach", r#"{"policies":[],"user":"alice"}"#, (500, "no policy names")),
        case("POST", "/api/v1/policy-mappings/attach", r#"{"policies":["nopolicy"],"user":"alice"}"#, (404, "")),
        case("POST", "/api/v1/policy-mappings/attach", r#"{"policies":["readwrite"],"user":"nobody"}"#, (404, "")),
    ]).await;
    assert_eq!(server.put("/api/v1/policies/readonly", POLICY).await.status, 200);
    let mapped = server.put("/api/v1/policy-mappings?policyName=readonly&userOrGroup=devs&isGroup=true", "").await;
    assert_eq!(mapped.status, 200, "{}", mapped.text());
    let entities = server.get("/api/v1/policy-mappings?group=devs&policy=readonly&user=alice").await;
    assert_eq!(entities.status, 200, "{}", entities.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn service_accounts_follow_their_rules() {
    let server = with_alice("iam-svcaccts").await;
    run(&server, &[
        case("PUT", "/api/v1/service-accounts", "not json", (400, "")),
        case("PUT", "/api/v1/service-accounts", r#"{"accessKey":"rootaccesskey","secretKey":"whatever-secret-1"}"#, (403, "same as admin")),
        case("PUT", "/api/v1/service-accounts", r#"{"accessKey":" spaced ","secretKey":"whatever-secret-1"}"#, (400, "")),
        case("PUT", "/api/v1/service-accounts", r#"{"accessKey":"ab","secretKey":"x"}"#, (500, "access key length")),
        case("PUT", "/api/v1/service-accounts", r#"{"targetUser":"nobody","accessKey":"nobodykey1","secretKey":"whatever-secret-1"}"#, (404, "does not exist")),
        case("PUT", "/api/v1/service-accounts", r#"{"targetUser":"alice","policy":"{not json"}"#, (400, "")),
        case("GET", "/api/v1/service-accounts/nokey", "", (404, "")),
        case("POST", "/api/v1/service-accounts/nokey", r#"{"newName":"x"}"#, (404, "")),
        case("DELETE", "/api/v1/service-accounts/nokey", "", (404, "")),
        case("GET", "/api/v1/access-keys/nokey", "", (404, "")),
        case("GET", "/api/v1/access-keys?listType=nonsense", "", (400, "invalid list type")),
        case("GET", "/api/v1/access-keys?listType=all&all=true&users=alice", "", (400, "")),
        case("GET", "/api/v1/temporary-accounts/nokey", "", (500, "temporary account does not exist")),
    ]).await;

    let expiration = (chrono::Utc::now() + chrono::Duration::days(30)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let created = server.put("/api/v1/service-accounts", format!(r#"{{"targetUser":"alice","accessKey":"alicekey01","secretKey":"alice-key-secret-1","name":"first","description":"for tests","expiration":"{expiration}","policy":{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}}]}}}}"#)).await;
    assert_eq!(created.status, 200, "{}", created.text());
    let info = server.get("/api/v1/service-accounts/alicekey01").await.json();
    assert_eq!((info["name"].as_str(), info["description"].as_str(), info["impliedPolicy"].as_bool()), (Some("first"), Some("for tests"), Some(false)));
    let updated = server.post("/api/v1/service-accounts/alicekey01", r#"{"newName":"second","newDescription":"changed","newStatus":"off","newSecretKey":"alice-key-secret-2"}"#).await;
    assert_eq!(updated.status, 200, "{}", updated.text());
    assert_eq!(server.get("/api/v1/service-accounts/alicekey01").await.json()["accountStatus"], "off");
    let bulk = server.get("/api/v1/access-keys?listType=svcacc-only&users=alice").await;
    assert_eq!(bulk.status, 200, "{}", bulk.text());
    assert_eq!(bulk.json()["alice"]["serviceAccounts"][0]["accessKey"], "alicekey01");
    assert_eq!(server.get("/api/v1/access-keys?listType=sts-only&users=alice").await.json(), serde_json::json!({}));
    assert_eq!(server.delete("/api/v1/service-accounts/alicekey01").await.status, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn tokens_are_revoked_for_a_user_by_a_type_or_in_full() {
    let server = with_alice("iam-tokens").await;
    run(&server, &[
        case("DELETE", "/api/v1/tokens/nosuchprovider?user=alice&fullRevoke=true", "", (403, "not allowed")),
        case("DELETE", "/api/v1/tokens/builtin?user=alice", "", (400, "")),
        case("DELETE", "/api/v1/tokens/builtin?user=alice&tokenRevokeType=app&fullRevoke=true", "", (400, "")),
        case("DELETE", "/api/v1/tokens/builtin", "", (400, "")),
    ]).await;
    let full = server.delete("/api/v1/tokens/builtin?user=alice&fullRevoke=true").await;
    assert_eq!(full.status, 200, "{}", full.text());
    let typed = server.delete("/api/v1/tokens/builtin?user=alice&tokenRevokeType=web").await;
    assert_eq!(typed.status, 200, "{}", typed.text());
}
