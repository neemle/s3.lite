//! The policy side of the service accounts: credentials that a session policy limits do not make or change keys even when the
//! policy allows the action, an authorization plugin decides instead of those rules, an account whose policy is empty has the
//! policies of its user, and the account of the site replication is not removed.
use crate::cmd::admin_handlers_users::{ALL_SVC_ACCTS_FILE, IAM_ASSETS_DIR};
use crate::cmd::tests::identity_world::{
    ADMIN_POLICY, READ_POLICY, Who, add_user, assume_role, send_as, service_account,
    start_with_users,
};
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::hubs::iam::ServiceAccountAdministration;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{
    AuthPorts, BucketConfigUpdates, BucketVersioningQueries, PoolDecommissionControl,
    RemoteTargetAdministration, ReplicationStatsUpdates, SITE_REPLICATOR_SVC_ACC, SrDepsPorts,
    accounts, site_replication_system,
};
use s3lite_types::cmd::EndpointsListExt;
use s3lite_types::reloc::iam::NewServiceAccountOpts;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use super::server::TestServer;
use crate::cmd::rest_kit::ZipBuf;
use s3lite_testkit::http_server::{HttpServer, Resp};
use s3lite_time::Timestamp;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn credentials_that_a_session_policy_limits_do_not_make_or_change_keys_even_when_it_allows_the_action() {
    let server = start_with_users("sa-policies-session").await;
    let (admin, alice) = (Who::user("admin1"), Who::user("alice"));
    let alice_key = service_account(&server, &alice, json!({})).await;
    let wide_open = [
        ("a temporary credential", assume_role(&server, &admin, Some(ADMIN_POLICY)).await),
        ("a service account", service_account(&server, &admin, json!({"policy": serde_json::from_str::<serde_json::Value>(ADMIN_POLICY).unwrap()})).await),
    ];
    for (what, who) in &wide_open {
        let made = send_as(&server, who, "PUT", "/api/v1/service-accounts", "{}").await;
        assert_eq!(made.status, 403, "{what} makes no key: {}", made.text());
        let changed = send_as(&server, who, "POST", &format!("/api/v1/service-accounts/{}", alice_key.access_key), r#"{"newName":"x"}"#).await;
        assert_eq!(changed.status, 403, "{what} changes no key: {}", changed.text());
    }
    let unlimited = assume_role(&server, &admin, None).await;
    let made = send_as(&server, &unlimited, "PUT", "/api/v1/service-accounts", "{}").await;
    assert_eq!(made.status, 200, "{}", made.text());
}

/// An authorization plugin that allows every action but those of bob.
fn plugin_without_bob() -> HttpServer {
    HttpServer::start(|_, request| {
        let input: serde_json::Value = serde_json::from_slice(&request.body).unwrap_or_default();
        Resp::json(200, &json!({"result": input["input"]["account"] != "bob"}))
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn under_an_authorization_plugin_the_plugin_decides_who_makes_changes_and_removes_keys_of_whom() {
    let plugin = plugin_without_bob();
    let server = TestServer::start_configured("sa-policies-plugin", &[format!("policy_plugin url={}", plugin.base())]).await;
    let (alice, bob) = (add_user(&server, "alice", None).await, add_user(&server, "bob", None).await);
    let narrowed = assume_role(&server, &alice, Some(READ_POLICY)).await;

    let by_session_limited = service_account(&server, &narrowed, json!({})).await;
    let key = server.get(&format!("/api/v1/service-accounts/{}", by_session_limited.access_key)).await.json();
    assert_eq!(key["parentUser"], "alice", "{key}");
    let with_policy = service_account(&server, &alice, json!({"policy": serde_json::from_str::<serde_json::Value>(READ_POLICY).unwrap()})).await;
    let by_account_with_policy = service_account(&server, &with_policy, json!({})).await;
    let key = server.get(&format!("/api/v1/service-accounts/{}", by_account_with_policy.access_key)).await.json();
    assert_eq!((key["parentUser"].as_str(), key["impliedPolicy"].as_bool()), (Some("alice"), Some(true)), "the key made by an account with a policy has no policy of that account: {key}");
    let of_root = service_account(&server, &alice, json!({"targetUser": "rootaccesskey"})).await;
    let changed = send_as(&server, &alice, "POST", &format!("/api/v1/service-accounts/{}", of_root.access_key), r#"{"newName":"by alice"}"#).await;
    assert_eq!(changed.status, 200, "{}", changed.text());
    let listed = send_as(&server, &alice, "GET", "/api/v1/service-accounts?user=rootaccesskey", "").await.json();
    assert_eq!(listed["accounts"][0]["name"], "by alice", "{listed}");
    let revoked = send_as(&server, &alice, "DELETE", "/api/v1/tokens/builtin?user=rootaccesskey&fullRevoke=true", "").await;
    assert_eq!(revoked.status, 200, "{}", revoked.text());
    let removed = send_as(&server, &alice, "DELETE", &format!("/api/v1/service-accounts/{}", of_root.access_key), "").await;
    assert_eq!(removed.status, 200, "{}", removed.text());

    for (method, path) in [("GET", "/api/v1/service-accounts"), ("PUT", "/api/v1/service-accounts"), ("DELETE", "/api/v1/service-accounts/nokey")] {
        let refused = send_as(&server, &bob, method, path, "{}").await;
        assert_eq!(refused.status, if path.ends_with("nokey") { 404 } else { 403 }, "{method} {path}: {}", refused.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_whose_policy_is_empty_has_the_policies_of_its_user_and_a_key_of_the_replication_is_kept() {
    let server = start_with_users("sa-policies-empty").await;
    let accounts = r#"{
        "emptykey1": {"parent": "alice", "accessKey": "emptykey1", "secretKey": "empty-secret-123", "claims": {"sa-policy": "embedded-policy", "sessionPolicy": "e30="}, "sessionPolicy": null, "status": "on"},
        "nullkey1": {"parent": "alice", "accessKey": "nullkey1", "secretKey": "null-secret-1234", "claims": {"sa-policy": "inherited-policy"}, "sessionPolicy": null, "status": "on"}
    }"#;
    let mut zip = ZipBuf::new();
    zip.add(&path_join(&[IAM_ASSETS_DIR, ALL_SVC_ACCTS_FILE]), 0o600, Timestamp::now(), accounts.as_bytes()).unwrap();
    let imported = server.put("/api/v1/iam/import", zip.finish().unwrap()).await;
    assert_eq!(imported.status, 200, "{}", imported.text());
    for key in ["emptykey1", "nullkey1"] {
        let info = server.get(&format!("/api/v1/service-accounts/{key}")).await.json();
        assert_eq!(info["impliedPolicy"], true, "{key}: {info}");
        assert!(info["policy"].as_str().unwrap().contains("s3:*"), "the policy of alice: {key}: {info}");
        let access_key = server.get(&format!("/api/v1/access-keys/{key}")).await.json();
        assert_eq!(access_key["impliedPolicy"], true, "{key}: {access_key}");
    }

    let kept = server.delete(&format!("/api/v1/service-accounts/{SITE_REPLICATOR_SVC_ACC}")).await;
    assert_eq!(kept.status, 404, "without site replication that account does not exist: {}", kept.text());
    let not_an_account = server.delete("/api/v1/service-accounts/alice").await;
    assert_eq!(not_an_account.status, 404, "a user is no service account: {}", not_an_account.text());
    // the site replication signs the tokens with the key of its own account
    let options = NewServiceAccountOpts { access_key: SITE_REPLICATOR_SVC_ACC.to_string(), secret_key: "replicator-secret-123".to_string(), allow_site_replicator_account: true, ..Default::default() };
    server.app.iam.iam_sys.new_service_account(&s3lite_ctx::Ctx::background(), "rootaccesskey", Vec::new(), options).await.unwrap();
    *site_replication_system(&server.app.repl).enabled.write() = true;
    let kept = server.delete(&format!("/api/v1/service-accounts/{SITE_REPLICATOR_SVC_ACC}")).await;
    *site_replication_system(&server.app.repl).enabled.write() = false;
    assert_eq!(kept.status, 400, "the account of the site replication is not removed by hand: {}", kept.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_that_inherits_the_policy_of_its_user_makes_keys_whatever_claims_it_carries() {
    let server = start_with_users("sa-policies-inherit").await;
    let accounts = r#"{"mixedkey1":{"parent":"alice","accessKey":"mixedkey1","secretKey":"mixedkey-secret-1","claims":{"sa-policy":"inherited-policy","sessionPolicy":"e30="},"status":"on"}}"#;
    let mut zip = ZipBuf::new();
    zip.add(&path_join(&[IAM_ASSETS_DIR, ALL_SVC_ACCTS_FILE]), 0o600, Timestamp::now(), accounts.as_bytes()).unwrap();
    assert_eq!(server.put("/api/v1/iam/import", zip.finish().unwrap()).await.status, 200);
    let mixed = Who { access_key: "mixedkey1".to_string(), secret_key: "mixedkey-secret-1".to_string(), session_token: String::new() };
    let made = service_account(&server, &mixed, json!({})).await;
    let key = server.get(&format!("/api/v1/service-accounts/{}", made.access_key)).await.json();
    assert_eq!((key["parentUser"].as_str(), key["impliedPolicy"].as_bool()), (Some("alice"), Some(true)), "{key}");
}
