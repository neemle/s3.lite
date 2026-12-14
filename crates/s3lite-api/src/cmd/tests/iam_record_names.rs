//! The names that the admin API takes from a request body and that become a folder or a file of an IAM record.
use super::identity_world::{Who, send_as, start_with_users};
use super::server::TestServer;
use crate::cmd::rest_kit::ZipBuf;
use crate::cmd::admin_handlers_users::{
    ALL_GROUPS_FILE, ALL_POLICIES_FILE, ALL_SVC_ACCTS_FILE, ALL_USERS_FILE, IAM_ASSETS_DIR, USER_POLICY_MAPPINGS_FILE,
};
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_time::Timestamp;

const POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#;

/// Whether a drive holds the document at this path below `config`.
fn stored(server: &TestServer, document: &str) -> bool {
    server.app.infra.drives.snapshot().into_iter().flatten().any(|drive| {
        std::path::Path::new(&drive.endpoint().path).join(".s3lite.sys/config").join(document).exists()
    })
}

async fn import(server: &TestServer, file: &str, document: String) {
    let mut zip = ZipBuf::new();
    zip.add(&path_join(&[IAM_ASSETS_DIR, file]), 0o600, Timestamp::now(), document.as_bytes()).unwrap();
    server.put("/api/v1/iam/import", zip.finish().unwrap()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_access_key_with_a_dot_segment_is_refused() {
    let server = start_with_users("record-name-account").await;
    let body = r#"{"accessKey":"../spare/zz","secretKey":"spare-key-secret-1"}"#;

    let reply = send_as(&server, &Who::user("alice"), "PUT", "/api/v1/service-accounts", body).await;

    assert!(!stored(&server, "iam/spare/zz/identity.json"), "stored outside the folder: {}", reply.text());
    assert_eq!(reply.status, 400, "{}", reply.text());
}

fn imported_documents() -> [(&'static str, String, &'static str); 5] {
    let user = r#"{"../spare/zz":{"secretKey":"spare-user-secret-1","status":"enabled"}}"#;
    let group = r#"{"../spare/zz":{"version":1,"members":[],"status":"enabled"}}"#;
    let account = r#"{"zz":{"parent":"alice","accessKey":"../spare/zz","secretKey":"spare-key-secret-1"}}"#;
    let mapping = r#"{"../spare/zz":{"version":1,"policy":"readwrite"}}"#;
    [
        (ALL_POLICIES_FILE, format!(r#"{{"../spare/zz":{POLICY}}}"#), "iam/spare/zz/policy.json"),
        (ALL_USERS_FILE, user.to_string(), "iam/spare/zz/identity.json"),
        (ALL_GROUPS_FILE, group.to_string(), "iam/spare/zz/members.json"),
        (ALL_SVC_ACCTS_FILE, account.to_string(), "iam/spare/zz/identity.json"),
        (USER_POLICY_MAPPINGS_FILE, mapping.to_string(), "iam/policydb/spare/zz.json"),
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn an_import_stores_no_record_under_a_name_with_a_dot_segment() {
    let server = start_with_users("record-name-import").await;
    for (file, document, path) in imported_documents() {
        import(&server, file, document).await;
        assert!(!stored(&server, path), "{file} stored {path}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_access_key_with_a_slash_is_still_accepted() {
    let server = start_with_users("record-name-slash").await;
    let body = r#"{"accessKey":"team/key01","secretKey":"team-key-secret-1"}"#;

    let reply = send_as(&server, &Who::user("alice"), "PUT", "/api/v1/service-accounts", body).await;

    assert_eq!(reply.status, 200, "{}", reply.text());
    assert!(stored(&server, "iam/service-accounts/team/key01/identity.json"));
}
