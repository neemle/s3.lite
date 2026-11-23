//! Identity calls on states of the IAM that the ordinary flows do not make: a mapping of policies that cannot be read, a role that
//! the server does not know, a node whose notification system is not up, and the listings that leave out a user without keys.
use crate::cmd::admin_handlers_users::{ALL_SVC_ACCTS_FILE, IAM_ASSETS_DIR};
use crate::cmd::peer_rest_server::reply;
use crate::cmd::tests::identity_world::{
    Who, add_user, assume_role, plant_unreadable_document, send_as, service_account,
    start_with_users,
};
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{AuthPorts, PoolDecommissionControl, SrDepsPorts, accounts, document, notification, service};
use s3lite_types::cmd::EndpointsListExt;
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

fn zip_of(files: &[(&str, String)]) -> Vec<u8> {
    let mut zip = ZipBuf::new();
    for (file, document) in files {
        zip.add(&path_join(&[IAM_ASSETS_DIR, file]), 0o600, Timestamp::now(), document.as_bytes()).unwrap();
    }
    zip.finish().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_calls_that_need_the_policies_of_a_user_say_so_when_the_mapping_of_the_user_cannot_be_read() {
    let server = start_with_users("leftovers-mapping").await;
    let (root, bob) = (Who::root(), Who::user("bob"));
    let temp = assume_role(&server, &bob, None).await;
    let service = service_account(&server, &root, json!({"targetUser": "bob"})).await;
    plant_unreadable_document(&server, "policydb/users/bob.json");
    for (what, caller, path) in [
        ("the account of bob", &bob, "/api/v1/account".to_string()),
        ("a temporary account of bob", &root, format!("/api/v1/temporary-accounts/{}", temp.access_key)),
        ("a service account of bob", &root, format!("/api/v1/service-accounts/{}", service.access_key)),
        ("an access key of bob", &root, format!("/api/v1/access-keys/{}", service.access_key)),
    ] {
        let reply = send_as(&server, caller, "GET", &path, "").await;
        assert_eq!(reply.status, 500, "{what}: {}", reply.text());
        assert!(reply.text().contains("file is corrupted"), "{what}: {}", reply.text());
    }
    let listed = send_as(&server, &bob, "GET", "/api/v1/service-accounts", "").await;
    assert_eq!(listed.status, 403, "a user whose policies cannot be read does not list even the own keys: {}", listed.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_of_a_role_that_the_server_does_not_know_has_no_policy_to_show() {
    let server = start_with_users("leftovers-role").await;
    let accounts = r#"{"rolekey1":{"parent":"alice","accessKey":"rolekey1","secretKey":"rolekey-secret-12","claims":{"sa-policy":"inherited-policy","roleArn":"arn:minio:iam:::role/nobody"},"status":"on"}}"#;
    let imported = server.put("/api/v1/iam/import", zip_of(&[(ALL_SVC_ACCTS_FILE, accounts.to_string())])).await;
    assert_eq!(imported.json()["added"]["serviceAccounts"], json!(["rolekey1"]), "{}", imported.text());
    let role = Who { access_key: "rolekey1".to_string(), secret_key: "rolekey-secret-12".to_string(), session_token: String::new() };
    let reply = send_as(&server, &role, "GET", "/api/v1/account", "").await;
    assert_eq!(reply.status, 500, "{}", reply.text());
    assert!(reply.text().contains("is not defined"), "{}", reply.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_whose_notification_system_is_not_up_does_not_serve_the_account() {
    let server = start_with_users("leftovers-notification").await;
    let notification = server.app.notify.notification_sys.write().take();
    let reply = server.get("/api/v1/account").await;
    *server.app.notify.notification_sys.write() = notification;
    assert_eq!(reply.status, 503, "{}", reply.text());
    assert!(reply.text().contains("Server not initialized"), "{}", reply.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_policy_is_set_on_a_user_that_exists_and_not_on_a_temporary_account() {
    let server = start_with_users("leftovers-targets").await;
    let temp = assume_role(&server, &Who::user("alice"), None).await;
    let refused = server.put(&format!("/api/v1/policy-mappings?policyName=readonly&userOrGroup={}&isGroup=false", temp.access_key), "").await;
    assert_eq!(refused.status, 403, "{}", refused.text());
    let versionless = server.put("/api/v1/policies/versionless", r#"{"Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#).await;
    assert_eq!(versionless.status, 400, "{}", versionless.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_listing_of_one_kind_of_keys_leaves_out_the_users_that_have_none() {
    let server = start_with_users("leftovers-listing").await;
    assume_role(&server, &Who::user("alice"), None).await;
    for (query, expected) in [
        ("listType=sts-only&users=alice", json!(["alice"])),
        ("listType=svcacc-only&users=alice", json!([])),
        ("listType=svcacc-only&users=bob", json!([])),
        ("listType=sts-only&users=bob", json!([])),
    ] {
        let listed = server.get(&format!("/api/v1/access-keys?{query}")).await.json();
        let mut users: Vec<&String> = listed.as_object().unwrap().keys().collect();
        users.sort();
        assert_eq!(json!(users), expected, "{query}: {listed}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_of_a_node_with_a_plugin_lists_the_own_keys_when_the_plugin_agrees() {
    let plugin = HttpServer::start(|_, _| Resp::json(200, &json!({"result": true})));
    let server = TestServer::start_configured("leftovers-plugin", &[format!("policy_plugin url={}", plugin.base())]).await;
    let alice = add_user(&server, "alice", None).await;
    let own = send_as(&server, &alice, "GET", "/api/v1/service-accounts", "").await;
    assert_eq!(own.status, 200, "{}", own.text());
}
