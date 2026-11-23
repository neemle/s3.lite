//! What the identity calls answer when the IAM cannot do its part: a node whose IAM did not finish its start, a node that lost
//! the drives that hold the IAM documents, and documents that cannot be read.
use crate::cmd::admin_handlers_site_replication::failed;
use crate::cmd::admin_handlers_users::{
    ALL_GROUPS_FILE, ALL_POLICIES_FILE, ALL_SVC_ACCTS_FILE, ALL_USERS_FILE,
    GROUP_POLICY_MAPPINGS_FILE, IAM_ASSETS_DIR, STS_USER_POLICY_MAPPINGS_FILE,
    USER_POLICY_MAPPINGS_FILE,
};
use crate::cmd::peer_rest_server::reply;
use crate::cmd::tests::identity_world::{
    READ_POLICY, Who, assume_role, iam_without_documents, lose_drives, service_account,
    start_with_users,
};
use s3lite_config::internal::config::drive;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{PoolDecommissionControl, ZipIn, account, accounts, document, service};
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
use s3lite_time::Timestamp;
use serde_json::json;

/// A zip of IAM documents (file name and content).
fn zip_of(files: &[(&str, String)]) -> Vec<u8> {
    let mut zip = ZipBuf::new();
    for (file, document) in files {
        zip.add(&path_join(&[IAM_ASSETS_DIR, file]), 0o600, Timestamp::now(), document.as_bytes()).unwrap();
    }
    zip.finish().unwrap()
}

/// The files of the IAM documents on the drives that match the path below `config/iam`, made unreadable.
fn corrupt_documents(server: &TestServer, document: &str) {
    for drive in server.app.infra.drives.snapshot().into_iter().flatten() {
        let file = std::path::Path::new(&drive.endpoint().path).join(".s3lite.sys/config/iam").join(document).join("xl.meta");
        assert!(file.exists(), "no document {}", file.display());
        std::fs::write(file, b"garbage").unwrap();
    }
}

struct Call {
    method: &'static str,
    path: &'static str,
    body: &'static str,
}

const fn call(method: &'static str, path: &'static str, body: &'static str) -> Call {
    Call { method, path, body }
}

/// Calls of the identity handlers, each with a request that is valid on a server that is up.
fn iam_calls() -> Vec<Call> {
    vec![
        call("GET", "/api/v1/users?bucket=photos", ""),
        call("GET", "/api/v1/users", ""),
        call("GET", "/api/v1/users/alice", ""),
        call("PUT", "/api/v1/users/zed", r#"{"secretKey":"zed-secret-123","status":"enabled"}"#),
        call("DELETE", "/api/v1/users/alice", ""),
        call("PUT", "/api/v1/users/alice/status?status=disabled", ""),
        call("GET", "/api/v1/groups", ""),
        call("GET", "/api/v1/groups/devs", ""),
        call("PUT", "/api/v1/groups/devs/members", r#"{"members":["alice"]}"#),
        call("PUT", "/api/v1/groups/devs/members", r#"{"members":["alice"],"isRemove":true}"#),
        call("PUT", "/api/v1/groups/devs/status?status=disabled", ""),
        call("GET", "/api/v1/policies", ""),
        call("GET", "/api/v1/policies?bucket=photos", ""),
        call("GET", "/api/v1/policies/readonly", ""),
        call("PUT", "/api/v1/policies/zzz", READ_POLICY),
        call("DELETE", "/api/v1/policies/readonly", ""),
        call("GET", "/api/v1/policy-mappings", ""),
        call("PUT", "/api/v1/policy-mappings?policyName=readonly&userOrGroup=bob&isGroup=false", ""),
        call("PUT", "/api/v1/policy-mappings?policyName=readonly&userOrGroup=devs&isGroup=true", ""),
        call("POST", "/api/v1/policy-mappings/attach", r#"{"policies":["readonly"],"user":"bob"}"#),
        call("POST", "/api/v1/policy-mappings/detach", r#"{"policies":["readwrite"],"user":"alice"}"#),
        call("PUT", "/api/v1/service-accounts", "{}"),
        call("PUT", "/api/v1/service-accounts", r#"{"targetUser":"alice"}"#),
        call("GET", "/api/v1/service-accounts", ""),
        call("GET", "/api/v1/service-accounts?user=alice", ""),
        call("GET", "/api/v1/temporary-accounts/nokey", ""),
        call("GET", "/api/v1/access-keys?listType=all", ""),
        call("GET", "/api/v1/access-keys?listType=all&all=true", ""),
        call("GET", "/api/v1/access-keys?listType=all&users=alice", ""),
        call("DELETE", "/api/v1/tokens/builtin?user=alice&fullRevoke=true", ""),
        call("GET", "/api/v1/ldap/policy-mappings", ""),
        call("GET", "/api/v1/ldap/access-keys?userDN=alice", ""),
        call("GET", "/api/v1/ldap/access-keys?listType=all", ""),
        call("GET", "/api/v1/iam/export", ""),
    ]
}

/// The status of a call on a node whose IAM is not loaded: it asks to try again, but for the calls that the documents of the
/// IAM do not decide (an unknown user, an empty list, the LDAP configuration, the export that names its file).
fn not_ready_status(call: &Call) -> u16 {
    match (call.method, call.path, call.body) {
        ("PUT", "/api/v1/service-accounts", r#"{"targetUser":"alice"}"#) => 404,
        ("GET", "/api/v1/access-keys?listType=all" | "/api/v1/access-keys?listType=all&users=alice", _) => 200,
        ("GET", "/api/v1/ldap/access-keys?userDN=alice" | "/api/v1/ldap/access-keys?listType=all" | "/api/v1/iam/export", _) => 500,
        _ => 503,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_whose_iam_is_not_loaded_asks_to_try_again() {
    let server = start_with_users("failures-not-ready").await;
    server.make_bucket("photos").await;
    iam_without_documents(&server);
    let mut calls = iam_calls();
    calls.push(call("DELETE", "/api/v1/service-accounts/nokey", ""));
    let mut wrong = Vec::new();
    for call in calls {
        let reply = server.send(server.call(call.method, call.path).body(call.body)).await;
        let expected = not_ready_status(&call);
        let asks_to_retry = reply.text().contains("Server not initialized");
        let names_the_file = expected == 500 && reply.text().contains("error exporting iam-assets/policies.json");
        if reply.status != expected || (expected == 503 || names_the_file) != asks_to_retry {
            wrong.push(format!("{} {} {}: {} {:.150}", call.method, call.path, call.body, reply.status, reply.text()));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Calls that change the IAM documents, each with a request that is valid on a server that is up (a service account is made
/// for the key `{account}`).
const IAM_WRITES: [(&str, &str, &str); 12] = [
    ("PUT", "/api/v1/users/zed", r#"{"secretKey":"zed-secret-123","status":"enabled"}"#),
    ("DELETE", "/api/v1/users/bob", ""),
    ("PUT", "/api/v1/users/bob/status?status=disabled", ""),
    ("PUT", "/api/v1/groups/devs/members", r#"{"members":["bob"]}"#),
    ("PUT", "/api/v1/groups/devs/members", r#"{"members":["alice"],"isRemove":true}"#),
    ("PUT", "/api/v1/groups/devs/status?status=disabled", ""),
    ("PUT", "/api/v1/service-accounts", "{}"),
    ("POST", "/api/v1/service-accounts/{account}", r#"{"newName":"x"}"#),
    ("DELETE", "/api/v1/service-accounts/{account}", ""),
    ("DELETE", "/api/v1/policies/adminonly", ""),
    ("PUT", "/api/v1/policy-mappings?policyName=readonly&userOrGroup=bob&isGroup=false", ""),
    ("POST", "/api/v1/policy-mappings/attach", r#"{"policies":["readonly"],"user":"bob"}"#),
];

#[tokio::test(flavor = "multi_thread")]
async fn a_node_that_lost_its_drives_does_not_claim_a_change_of_the_identity_documents() {
    let mut wrong = Vec::new();
    for (method, path, body) in IAM_WRITES {
        let server = start_with_users("failures-lost").await;
        server.put("/api/v1/groups/devs/members", r#"{"members":["alice"]}"#).await;
        let account = service_account(&server, &Who::user("alice"), json!({})).await;
        lose_drives(&server).await;
        let reply = server.send(server.call(method, &path.replace("{account}", &account.access_key)).body(body)).await;
        if reply.status < 400 {
            wrong.push(format!("{method} {path} {body}: {} {:.150}", reply.status, reply.text()));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_that_lost_its_drives_cannot_list_the_buckets_of_an_account() {
    let server = start_with_users("failures-lost-read").await;
    lose_drives(&server).await;
    assert_eq!(server.get("/api/v1/account").await.status, 503, "the buckets are listed from the drives");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_import_that_the_iam_cannot_store_reports_or_refuses_by_the_kind_of_document() {
    let server = start_with_users("failures-import").await;
    let account = service_account(&server, &Who::user("alice"), json!({})).await;
    lose_drives(&server).await;
    let service = |access_key: &str| format!(r#"{{"{access_key}":{{"parent":"alice","accessKey":"{access_key}","secretKey":"alice-key-secret-1"}}}}"#);
    let refused = [
        ("a policy", (ALL_POLICIES_FILE, json!({"zzz": serde_json::from_str::<serde_json::Value>(READ_POLICY).unwrap()}).to_string())),
        ("the removal of a policy", (ALL_POLICIES_FILE, r#"{"readonly":{}}"#.to_string())),
        ("a service account that exists", (ALL_SVC_ACCTS_FILE, service(&account.access_key))),
    ];
    for (what, file) in refused {
        let imported = server.put("/api/v1/iam/import", zip_of(&[file])).await;
        assert_eq!(imported.status, 500, "{what}: {}", imported.text());
    }
    let reported = [
        ("users", (ALL_USERS_FILE, r#"{"zed":{"secretKey":"zed-secret-123","status":"enabled"}}"#.to_string()), "users"),
        ("groups", (ALL_GROUPS_FILE, r#"{"ops":{"members":["alice"],"status":"enabled"}}"#.to_string()), "groups"),
        ("service accounts", (ALL_SVC_ACCTS_FILE, service("newservice1")), "serviceAccounts"),
        ("user policies", (USER_POLICY_MAPPINGS_FILE, r#"{"bob":{"version":0,"policy":"readonly"}}"#.to_string()), "userPolicies"),
        ("group policies", (GROUP_POLICY_MAPPINGS_FILE, r#"{"devs":{"version":0,"policy":"readonly"}}"#.to_string()), "groupPolicies"),
        ("sts policies", (STS_USER_POLICY_MAPPINGS_FILE, r#"{"someone":{"version":0,"policy":"readonly"}}"#.to_string()), "stsPolicies"),
    ];
    for (what, file, failed) in reported {
        let imported = server.put("/api/v1/iam/import", zip_of(&[file])).await;
        assert_eq!(imported.status, 200, "{what}: {}", imported.text());
        assert_eq!(imported.json()["failed"][failed].as_array().map(Vec::len), Some(1), "{what}: {}", imported.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_import_cannot_replace_a_service_account_whose_document_cannot_be_read() {
    let server = start_with_users("failures-import-service").await;
    let account = service_account(&server, &Who::user("alice"), json!({})).await;
    corrupt_documents(&server, &format!("service-accounts/{}/identity.json", account.access_key));
    let files = [(ALL_SVC_ACCTS_FILE, format!(r#"{{"{0}":{{"parent":"alice","accessKey":"{0}","secretKey":"alice-key-secret-1"}}}}"#, account.access_key))];
    let imported = server.put("/api/v1/iam/import", zip_of(&files)).await;
    assert_eq!(imported.status, 500, "{}", imported.text());
    assert!(imported.text().contains("svcaccts.json"), "{}", imported.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_import_of_mappings_refuses_a_temporary_user_and_a_state_of_the_iam_it_cannot_read() {
    let server = start_with_users("failures-import-mappings").await;
    let temp = assume_role(&server, &Who::user("alice"), None).await;
    let mapping = |name: &str| format!(r#"{{"{name}":{{"version":0,"policy":"readonly"}}}}"#);
    for file in [USER_POLICY_MAPPINGS_FILE, STS_USER_POLICY_MAPPINGS_FILE] {
        let imported = server.put("/api/v1/iam/import", zip_of(&[(file, mapping(&temp.access_key))])).await;
        assert_eq!(imported.status, 500, "{file}: {}", imported.text());
    }
    let group = server.put("/api/v1/iam/import", zip_of(&[(GROUP_POLICY_MAPPINGS_FILE, mapping("devs"))])).await;
    assert_eq!(group.status, 200, "a group has no temporary credentials to refuse: {}", group.text());
    let sts = server.put("/api/v1/iam/import", zip_of(&[(STS_USER_POLICY_MAPPINGS_FILE, mapping("someone"))])).await;
    assert_eq!(sts.json()["added"]["stsPolicies"], json!([{"someone": ["readonly"]}]), "{}", sts.text());
    iam_without_documents(&server);
    let unready = server.put("/api/v1/iam/import", zip_of(&[(USER_POLICY_MAPPINGS_FILE, mapping("bob"))])).await;
    assert_eq!(unready.status, 500, "{}", unready.text());
    let accounts = r#"{"anykey001":{"parent":"alice","accessKey":"anykey001","secretKey":"anykey-secret-123"}}"#;
    let unready = server.put("/api/v1/iam/import", zip_of(&[(ALL_SVC_ACCTS_FILE, accounts.to_string())])).await;
    assert_eq!(unready.status, 500, "{}", unready.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_export_names_the_file_of_the_service_accounts_when_the_user_of_them_cannot_be_read() {
    let server = start_with_users("failures-export").await;
    service_account(&server, &Who::user("alice"), json!({})).await;
    corrupt_documents(&server, "users/alice/identity.json");
    let exported = server.get("/api/v1/iam/export").await;
    assert_eq!(exported.status, 500, "{}", exported.text());
    assert!(exported.text().contains("error exporting iam-assets/svcaccts.json"), "{}", exported.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_export_has_the_users_with_the_status_of_their_credentials() {
    let server = start_with_users("failures-export-status").await;
    assert_eq!(server.put("/api/v1/users/bob/status?status=disabled", "").await.status, 200);
    let exported = server.get("/api/v1/iam/export").await;
    let mut archive = ZipIn::new(exported.body.to_vec()).unwrap();
    let mut users = String::new();
    std::io::Read::read_to_string(&mut archive.open(&path_join(&[IAM_ASSETS_DIR, ALL_USERS_FILE])).unwrap(), &mut users).unwrap();
    let users: serde_json::Value = serde_json::from_str(&users).unwrap();
    assert_eq!((users["bob"]["status"].as_str(), users["alice"]["status"].as_str()), (Some("disabled"), Some("enabled")), "{users}");
}
