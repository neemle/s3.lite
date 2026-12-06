//! The KMS API of the admin API against a server with a built-in KMS (one static key).
use super::server::TestServer;
use crate::internal::kms;
use std::sync::Arc;

const KEY: &str = "default-key";

async fn server_with_kms(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    let builtin = kms::new_builtin(KEY, &[7u8; 32]).expect("the built-in KMS");
    *server.app.cells.cfg.kms.write() = Some(Arc::new(*builtin));
    server
}

#[tokio::test(flavor = "multi_thread")]
async fn the_kms_answers_its_status_apis_metrics_and_version() {
    let server = server_with_kms("kms-info").await;
    for path in ["/api/v1/kms/status", "/api/v1/kms/version"] {
        let reply = server.get(path).await;
        assert_eq!(reply.status, 200, "{path}: {}", reply.text());
    }
    let apis = server.get("/api/v1/kms/apis").await;
    assert_eq!(apis.status, 500, "a built-in KMS has no API list: {}", apis.text());
    assert!(apis.text().contains("not supported"), "{}", apis.text());
    let metrics = server.get("/api/v1/kms/metrics").await;
    assert_eq!(metrics.status, 200, "{}", metrics.text());
    let latency = metrics.json()["kms_resp_time"].as_object().cloned().expect("the latency histogram");
    assert_eq!(latency.len(), 10, "{latency:?}");
    assert!(latency.contains_key("10000000"), "the bound of a bucket is written in nanoseconds: {latency:?}");
    assert!(server.get("/api/v1/kms/version").await.json()["version"].is_string());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_keys_of_the_kms_are_listed_and_probed() {
    let server = server_with_kms("kms-keys").await;
    let keys = server.get("/api/v1/kms/keys").await;
    assert_eq!(keys.status, 200, "{}", keys.text());
    assert_eq!(keys.json()[0]["name"], KEY);
    let none = server.get("/api/v1/kms/keys?pattern=zzz").await;
    assert_eq!(none.status, 200, "{}", none.text());
    assert_eq!(none.json().as_array().map(Vec::len), Some(0));

    let status = server.get(&format!("/api/v1/kms/keys/{KEY}/status")).await;
    assert_eq!(status.status, 200, "{}", status.text());
    assert_eq!(status.json()["key-id"], KEY);
    let unknown = server.get("/api/v1/kms/keys/no-such-key/status").await;
    assert_eq!(unknown.status, 200, "the probe reports what failed in the status");
    assert!(unknown.json()["encryption-error"].as_str().is_some_and(|error| !error.is_empty()), "{}", unknown.text());

    let created = server.post("/api/v1/kms/keys/another-key", "").await;
    assert!(created.status >= 400, "a built-in KMS does not create keys: {}", created.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_needs_the_kms_actions_for_the_keys_it_names() {
    let server = server_with_kms("kms-actions").await;
    assert_eq!(server.put("/api/v1/users/kmsuser", r#"{"secretKey":"kmsuser-secret-12","status":"enabled"}"#).await.status, 200);
    let policy = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["kms:KeyStatus","kms:ListKeys"],"Resource":["arn:s3lite:kms:::default-*"]}]}"#;
    assert_eq!(server.put("/api/v1/policies/kmsread", policy).await.status, 200);
    assert_eq!(server.put("/api/v1/policy-mappings?policyName=kmsread&userOrGroup=kmsuser&isGroup=false", "").await.status, 200);
    let as_user = |path: String| {
        let call = server.call("GET", Box::leak(path.into_boxed_str())).as_user("kmsuser", "kmsuser-secret-12");
        server.send(call)
    };
    let own = as_user(format!("/api/v1/kms/keys/{KEY}/status")).await;
    assert_eq!(own.status, 200, "{}", own.text());
    let other = as_user("/api/v1/kms/keys/other-key/status".to_string()).await;
    assert_eq!(other.status, 403, "{}", other.text());
    let listed = as_user("/api/v1/kms/keys".to_string()).await;
    assert_eq!(listed.status, 200, "{}", listed.text());
    let denied = as_user("/api/v1/kms/version".to_string()).await;
    assert_eq!(denied.status, 403, "{}", denied.text());
}
