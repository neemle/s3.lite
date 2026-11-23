//! The identity calls of the admin API on a server with the LDAP identity: what the internal users and groups API leaves to
//! the directory, the service accounts of LDAP users, and who lists which access keys of LDAP users. Without the LDAP
//! identity the calls of the LDAP API refuse.
use crate::cmd::admin_handlers_users::{ALL_GROUPS_FILE, IAM_ASSETS_DIR};
use crate::cmd::peer_rest_server::reply;
use crate::cmd::tests::identity_world::{
    Who, attach, element, iam_without_documents, lose_drives, send_as, service_account,
};
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_policy::domain::policy;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{PoolDecommissionControl, groups, service};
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
use super::server::{Reply, TestServer};
use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use s3lite_testkit::ldap_server::standard_directory::{self, ALICE, BOB, GROUPS, PEOPLE, SVC_DN, SVC_PW};
use crate::cmd::rest_kit::ZipBuf;
use s3lite_time::Timestamp;
use serde_json::json;

const GROUP_FILTER: &str = "(&(objectClass=groupOfNames)(member=%d))";

fn identity_line(directory: &LdapServer) -> String {
    format!(
        "identity_ldap server_addr={} server_insecure=on lookup_bind_dn=\"{SVC_DN}\" lookup_bind_password={SVC_PW} \
         user_dn_search_base_dn=\"{PEOPLE}\" user_dn_search_filter=\"(uid=%s)\" user_dn_attributes=\"cn, mail\" group_search_base_dn=\"{GROUPS}\" group_search_filter=\"{GROUP_FILTER}\"",
        directory.addr()
    )
}

/// A server with the LDAP identity; alice and bob are the people with a policy and a password, and `alice` is also in groups.
async fn start(tag: &str) -> (TestServer, LdapServer) {
    let directory = LdapServer::dir(standard_directory::standard().user(BOB, "bobpw"));
    let server = TestServer::start_configured(tag, &[identity_line(&directory)]).await;
    (server, directory)
}

async fn ldap_login(server: &TestServer, username: &str, password: &str) -> Who {
    let reply = server.send_unsigned_sts(&format!("Action=AssumeRoleWithLDAPIdentity&Version=2011-06-15&LDAPUsername={username}&LDAPPassword={password}")).await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    let body = reply.text();
    Who { access_key: element(&body, "AccessKeyId"), secret_key: element(&body, "SecretAccessKey"), session_token: element(&body, "SessionToken") }
}

async fn attach_ldap(server: &TestServer, policy: &str, user_dn: &str) {
    let mapped = server.post("/api/v1/ldap/policy-mappings/attach", json!({"policies": [policy], "user": user_dn}).to_string()).await;
    assert_eq!(mapped.status, 200, "{}", mapped.text());
}

fn message(reply: &Reply) -> String {
    serde_json::from_slice::<serde_json::Value>(&reply.body).ok().and_then(|body| body["error"].as_str().map(str::to_string)).unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn without_the_ldap_identity_the_calls_of_the_ldap_api_say_so() {
    let server = TestServer::start("ldap-admin-off").await;
    let attach = server.post("/api/v1/ldap/policy-mappings/attach", r#"{"policies":["readonly"],"user":"alice"}"#).await;
    assert_eq!(attach.status, 501, "{}", attach.text());
    assert!(message(&attach).contains("LDAP"), "{}", attach.text());
    let service = server.put("/api/v1/ldap/service-accounts", "{}").await;
    assert_eq!(service.status, 501, "{}", service.text());
    assert!(message(&service).contains("LDAP"), "{}", service.text());
    let listed = server.get("/api/v1/ldap/policy-mappings").await;
    assert_eq!(listed.status, 403, "{}", listed.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn with_the_ldap_identity_the_internal_users_and_groups_are_left_to_the_directory() {
    let (server, _directory) = start("ldap-admin-internal").await;
    let user = server.put("/api/v1/users/zed", r#"{"secretKey":"zed-secret-123","status":"enabled"}"#).await;
    assert_eq!(user.status, 403, "{}", user.text());
    let group = server.put("/api/v1/groups/devs/members", r#"{"members":["alice"]}"#).await;
    assert_eq!(group.status, 403, "{}", group.text());
    // a policy is set on the DN of a login name; the users the directory knows with a policy are listed
    let mapped = server.put("/api/v1/policy-mappings?policyName=readwrite&userOrGroup=alice&isGroup=false", "").await;
    assert_eq!(mapped.status, 200, "{}", mapped.text());
    let users = server.get("/api/v1/users").await.json();
    assert_eq!(users[ALICE]["policyName"], "readwrite", "{users}");
    for (user_or_group, status) in [("nobody", 404), ("rootaccesskey", 403)] {
        let reply = server.put(&format!("/api/v1/policy-mappings?policyName=readwrite&userOrGroup={user_or_group}&isGroup=false"), "").await;
        assert_eq!(reply.status, status, "{user_or_group}: {}", reply.text());
    }
    let group = server.put("/api/v1/policy-mappings?policyName=readwrite&userOrGroup=devs&isGroup=true", "").await;
    assert_eq!(group.status, 404, "the groups of the directory are no internal groups: {}", group.text());
    // the API of the internal users says where the LDAP one is
    let wrong_api = server.post("/api/v1/policy-mappings/attach", r#"{"policies":["readwrite"],"user":"nobody"}"#).await;
    assert_eq!(wrong_api.status, 404, "{}", wrong_api.text());
    assert!(wrong_api.text().contains("LDAP"), "{}", wrong_api.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_account_of_an_ldap_user_carries_the_dn_and_the_attributes_of_the_directory() {
    let (server, _directory) = start("ldap-admin-service").await;
    attach_ldap(&server, "readwrite", ALICE).await;
    attach_ldap(&server, "readwrite", BOB).await;
    // the other API of the service accounts finds the user in the directory too
    let by_root = service_account(&server, &Who::root(), json!({"targetUser": "alice"})).await;
    let key = server.get(&format!("/api/v1/access-keys/{}", by_root.access_key)).await.json();
    assert_eq!((key["parentUser"].as_str(), key["userProvider"].as_str()), (Some(ALICE), Some("ldap")), "{key}");
    let by_ldap_api = send_as(&server, &Who::root(), "PUT", "/api/v1/ldap/service-accounts", r#"{"targetUser":"bob"}"#).await;
    assert_eq!(by_ldap_api.status, 200, "{}", by_ldap_api.text());
    let key = server.get(&format!("/api/v1/access-keys/{}", by_ldap_api.json()["credentials"]["accessKey"].as_str().unwrap())).await.json();
    assert_eq!(key["parentUser"], BOB, "{key}");

    let alice = ldap_login(&server, "alice", "alicepw").await;
    for body in [json!({}), json!({"targetUser": ALICE}), json!({"targetUser": "alice"})] {
        for path in ["/api/v1/service-accounts", "/api/v1/ldap/service-accounts"] {
            let own = send_as(&server, &alice, "PUT", path, &body.to_string()).await;
            let expected = if !path.contains("ldap") && body["targetUser"] == "alice" { 403 } else { 200 };
            assert_eq!(own.status, expected, "{path} {body}: {}", own.text());
        }
    }
    let other = send_as(&server, &alice, "PUT", "/api/v1/ldap/service-accounts", &json!({"targetUser": BOB}).to_string()).await;
    assert_eq!(other.status, 403, "{}", other.text());
    // root is no LDAP user
    let root = server.put("/api/v1/ldap/service-accounts", "{}").await;
    assert_eq!(root.status, 404, "{}", root.text());
    assert!(root.text().contains("does not exist on LDAP server"), "{}", root.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_account_of_an_ldap_user_is_refused_when_the_directory_cannot_tell_who_the_user_is() {
    let directory = LdapServer::dir(standard_directory::standard().fail_search(PEOPLE, 2, 53));
    let server = TestServer::start_configured("ldap-admin-search", &[identity_line(&directory)]).await;
    for path in ["/api/v1/service-accounts", "/api/v1/ldap/service-accounts"] {
        let reply = server.put(path, r#"{"targetUser":"alice"}"#).await;
        assert_eq!(reply.status, 500, "{path}: {}", reply.text());
    }
    // the root user is looked up in the directory as the target of the account that it makes for itself
    let for_root = server.put("/api/v1/ldap/service-accounts", "{}").await;
    assert_eq!(for_root.status, 500, "{}", for_root.text());
    let mapped = server.put("/api/v1/policy-mappings?policyName=readonly&userOrGroup=alice&isGroup=false", "").await;
    assert_eq!(mapped.status, 500, "{}", mapped.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_policy_is_set_on_an_internal_group_by_the_name_the_directory_gives_it() {
    let (server, _directory) = start("ldap-admin-groups").await;
    let group = format!("cn=devs,{GROUPS}");
    let other = format!("cn=nogroup,{GROUPS}");
    let groups = json!({group.clone(): {"version": 1, "status": "enabled", "members": []}, other.clone(): {"version": 1, "status": "enabled", "members": []}}).to_string();
    let mut zip = ZipBuf::new();
    zip.add(&path_join(&[IAM_ASSETS_DIR, ALL_GROUPS_FILE]), 0o600, Timestamp::now(), groups.as_bytes()).unwrap();
    assert_eq!(server.put("/api/v1/iam/import", zip.finish().unwrap()).await.status, 200);
    let mapped = server.put(&format!("/api/v1/policy-mappings?policyName=readwrite&userOrGroup={group}&isGroup=true"), "").await;
    assert_eq!(mapped.status, 200, "{}", mapped.text());
    let unknown = server.put(&format!("/api/v1/policy-mappings?policyName=readwrite&userOrGroup={other}&isGroup=true"), "").await;
    assert_eq!(unknown.status, 404, "the directory does not know the group: {}", unknown.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ldap_user_lists_the_own_access_keys_and_an_administrator_those_of_the_others() {
    let (server, _directory) = start("ldap-admin-keys").await;
    attach_ldap(&server, "readwrite", ALICE).await;
    attach_ldap(&server, "readwrite", BOB).await;
    let alice = ldap_login(&server, "alice", "alicepw").await;
    let service = service_account(&server, &alice, json!({})).await;
    let bob_service = service_account(&server, &Who::root(), json!({"targetUser": "bob"})).await;

    let listed = |query: &str| format!("/api/v1/ldap/access-keys?{query}");
    let own = send_as(&server, &alice, "GET", &listed(&format!("userDN={ALICE}")), "").await.json();
    assert_eq!((own["stsKeys"][0]["accessKey"].as_str(), own["serviceAccounts"][0]["accessKey"].as_str()), (Some(alice.access_key.as_str()), Some(service.access_key.as_str())), "{own}");
    let denied = send_as(&server, &alice, "GET", &listed(&format!("userDN={BOB}")), "").await;
    assert_eq!(denied.status, 403, "{}", denied.text());
    let by_root = server.get(&listed(&format!("userDN={BOB}&listType=svcacc-only"))).await.json();
    assert_eq!(by_root["serviceAccounts"][0]["accessKey"], bob_service.access_key.as_str(), "{by_root}");

    let bulk = |query: &str| format!("/api/v1/ldap/access-keys?listType=svcacc-only&{query}");
    let everyone = server.get(&bulk("all=true")).await.json();
    let mut users: Vec<&String> = everyone.as_object().unwrap().keys().collect();
    users.sort();
    assert_eq!(users, [ALICE, BOB], "{everyone}");
    let denied = send_as(&server, &alice, "GET", &bulk("all=true"), "").await;
    assert_eq!(denied.status, 403, "{}", denied.text());
    let own = send_as(&server, &alice, "GET", &bulk(&format!("userDNs={ALICE}")), "").await.json();
    assert_eq!(own[ALICE]["serviceAccounts"][0]["accessKey"], service.access_key.as_str(), "{own}");
    let unknown = server.get(&bulk(&format!("userDNs={ALICE}&userDNs=uid=nobody,{PEOPLE}"))).await.json();
    assert_eq!(unknown.as_object().unwrap().keys().collect::<Vec<_>>(), [ALICE], "a user that the directory does not know is left out: {unknown}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_ldap_calls_of_a_node_without_iam_documents_ask_to_try_again() {
    let (server, _directory) = start("ldap-admin-not-ready").await;
    attach_ldap(&server, "readwrite", ALICE).await;
    iam_without_documents(&server);
    for (method, path, body) in [
        ("GET", format!("/api/v1/ldap/access-keys?userDN={ALICE}&listType=sts-only"), ""),
        ("GET", format!("/api/v1/ldap/access-keys?userDN={ALICE}&listType=svcacc-only"), ""),
        ("GET", format!("/api/v1/ldap/access-keys?listType=sts-only&userDNs={ALICE}"), ""),
        ("GET", "/api/v1/ldap/access-keys?listType=all&all=true".to_string(), ""),
        ("GET", "/api/v1/ldap/policy-mappings".to_string(), ""),
        ("PUT", "/api/v1/ldap/service-accounts".to_string(), r#"{"targetUser":"alice"}"#),
    ] {
        let reply = server.send(server.call(method, &path).body(body)).await;
        assert_eq!(reply.status, 503, "{method} {path}: {}", reply.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_that_lost_its_drives_does_not_make_a_service_account_of_an_ldap_user() {
    let (server, _directory) = start("ldap-admin-lost").await;
    attach_ldap(&server, "readwrite", ALICE).await;
    lose_drives(&server).await;
    let reply = server.put("/api/v1/ldap/service-accounts", r#"{"targetUser":"alice"}"#).await;
    assert!(reply.status >= 400, "{}", reply.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ldap_user_lists_the_own_keys_when_the_call_names_no_user() {
    let (server, _directory) = start("ldap-admin-self").await;
    attach_ldap(&server, "readwrite", ALICE).await;
    let alice = ldap_login(&server, "alice", "alicepw").await;
    let own = send_as(&server, &alice, "GET", "/api/v1/ldap/access-keys?userDN=", "").await.json();
    assert_eq!((own["stsKeys"][0]["accessKey"].as_str(), own["serviceAccounts"].is_null()), (Some(alice.access_key.as_str()), true), "{own}");
}
