//! The IAM export and import of the admin API: what one server exports another one imports, and what an import refuses.
use super::server::TestServer;
use crate::cmd::admin_handlers_users::{
    ALL_GROUPS_FILE, ALL_POLICIES_FILE, ALL_SVC_ACCTS_FILE, ALL_USERS_FILE, IAM_ASSETS_DIR,
    USER_POLICY_MAPPINGS_FILE,
};
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{PoolDecommissionControl, account, document, policies, target};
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
use crate::cmd::rest_kit::ZipBuf;
use s3lite_time::Timestamp;

const POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#;

fn zip_of(files: &[(&str, String)]) -> Vec<u8> {
    let mut zip = ZipBuf::new();
    for (file, document) in files {
        zip.add(&path_join(&[IAM_ASSETS_DIR, file]), 0o600, Timestamp::now(), document.as_bytes()).unwrap();
    }
    zip.finish().unwrap()
}

async fn source() -> (TestServer, Vec<u8>) {
    let server = TestServer::start("iam-export").await;
    assert_eq!(server.put("/api/v1/policies/readonly", POLICY).await.status, 200);
    assert_eq!(server.put("/api/v1/users/alice", r#"{"secretKey":"alice-secret-123","status":"enabled"}"#).await.status, 200);
    assert_eq!(server.put("/api/v1/groups/devs/members", r#"{"members":["alice"]}"#).await.status, 200);
    assert_eq!(server.put("/api/v1/policy-mappings?policyName=readonly&userOrGroup=alice&isGroup=false", "").await.status, 200);
    assert_eq!(server.put("/api/v1/policy-mappings?policyName=readonly&userOrGroup=devs&isGroup=true", "").await.status, 200);
    let account = server.put("/api/v1/service-accounts", r#"{"targetUser":"alice","accessKey":"alicekey01","secretKey":"alice-key-secret-1"}"#).await;
    assert_eq!(account.status, 200, "{}", account.text());
    let exported = server.get("/api/v1/iam/export").await;
    assert_eq!(exported.status, 200, "{}", exported.text());
    let archive = exported.body.to_vec();
    (server, archive)
}

#[tokio::test(flavor = "multi_thread")]
async fn what_one_server_exports_another_one_imports() {
    let (_source, archive) = source().await;
    let target = TestServer::start("iam-import").await;
    let imported = target.put("/api/v1/iam/import", archive.clone()).await;
    assert_eq!(imported.status, 200, "{}", imported.text());
    let report = imported.json();
    assert_eq!(report["added"]["users"], serde_json::json!(["alice"]), "{report}");
    assert_eq!(report["added"]["groups"], serde_json::json!(["devs"]), "{report}");
    assert!(report["added"]["policies"].as_array().is_some_and(|policies| policies.iter().any(|name| name == "readonly")), "{report}");
    assert_eq!(report["added"]["serviceAccounts"], serde_json::json!(["alicekey01"]), "{report}");
    assert_eq!(target.get("/api/v1/users/alice").await.status, 200);
    assert_eq!(target.get("/api/v1/groups/devs").await.json()["members"], serde_json::json!(["alice"]));
    assert_eq!(target.get("/api/v1/service-accounts/alicekey01").await.status, 200);
    let again = target.put("/api/v1/iam/import", archive).await;
    assert_eq!(again.status, 200, "an import over what it imported before replaces the service account: {}", again.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_import_that_is_not_a_zip_of_valid_documents_is_refused() {
    let server = TestServer::start("iam-import-bad").await;
    let mut seen = Vec::new();
    seen.push(("not a zip", server.put("/api/v1/iam/import", "not a zip").await.status));
    for (what, files) in [
        ("policies not json", vec![(ALL_POLICIES_FILE, "not json".to_string())]),
        ("policy not valid", vec![(ALL_POLICIES_FILE, r#"{"bad":{"Version":"2012-10-17","Statement":[{"Effect":"Maybe"}]}}"#.to_string())]),
        ("root user", vec![(ALL_USERS_FILE, r#"{"rootaccesskey":{"secretKey":"another-secret-1","status":"enabled"}}"#.to_string())]),
        ("user with spaces", vec![(ALL_USERS_FILE, r#"{" spaced":{"secretKey":"another-secret-1","status":"enabled"}}"#.to_string())]),
        ("group with spaces", vec![(ALL_GROUPS_FILE, r#"{" devs":{"members":[],"status":"enabled"}}"#.to_string())]),
        ("service account with spaces", vec![(ALL_SVC_ACCTS_FILE, r#"{"alicekey01":{"parent":"alice","accessKey":" key ","secretKey":"alice-key-secret-1"}}"#.to_string())]),
        ("session policy not valid", vec![(ALL_SVC_ACCTS_FILE, r#"{"alicekey01":{"parent":"alice","accessKey":"alicekey01","secretKey":"alice-key-secret-1","sessionPolicy":"{bad"}}"#.to_string())]),
    ] {
        seen.push((what, server.put("/api/v1/iam/import", zip_of(&files)).await.status));
    }
    assert_eq!(seen, [("not a zip", 400), ("policies not json", 400), ("policy not valid", 400), ("root user", 403), ("user with spaces", 400), ("group with spaces", 400), ("service account with spaces", 400), ("session policy not valid", 500)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_import_reports_what_it_could_not_apply_and_removes_a_blank_policy() {
    let (_source, _) = source().await;
    let server = TestServer::start("iam-import-report").await;
    assert_eq!(server.put("/api/v1/policies/old", POLICY).await.status, 200);
    let files = [
        (ALL_POLICIES_FILE, r#"{"old":{}}"#.to_string()),
        (ALL_USERS_FILE, r#"{"bob":{"secretKey":"x","status":"enabled"}}"#.to_string()),
        (USER_POLICY_MAPPINGS_FILE, r#"{"nobody":{"version":0,"policy":"nopolicy"}}"#.to_string()),
    ];
    let imported = server.put("/api/v1/iam/import", zip_of(&files)).await;
    assert_eq!(imported.status, 200, "{}", imported.text());
    let report = imported.json();
    assert_eq!(report["removed"]["policies"], serde_json::json!(["old"]), "{report}");
    assert_eq!(report["failed"]["users"][0]["name"], "bob", "{report}");
    assert_eq!(report["failed"]["userPolicies"][0]["name"], "nobody", "{report}");
    assert_eq!(server.get("/api/v1/policies/old").await.status, 404);
}
