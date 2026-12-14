//! The names that the admin API takes from a request body and that become a folder or a file of an IAM record.
use super::identity_world::{Who, send_as, start_with_users};
use super::server::{Reply, TestServer};
use crate::cmd::rest_kit::ZipBuf;
use crate::cmd::admin_handlers_users::{
    ALL_GROUPS_FILE, ALL_POLICIES_FILE, ALL_SVC_ACCTS_FILE, ALL_USERS_FILE, GROUP_POLICY_MAPPINGS_FILE, IAM_ASSETS_DIR,
    STS_USER_POLICY_MAPPINGS_FILE, USER_POLICY_MAPPINGS_FILE,
};
use crate::internal::auth;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_services::cmd::iam_system;
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::{new_group_info, new_mapped_policy, new_policy_doc, new_user_identity};

const POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#;

/// Whether a drive holds the document at this path below `config`.
fn stored(server: &TestServer, document: &str) -> bool {
    server.app.infra.drives.snapshot().into_iter().flatten().any(|drive| {
        std::path::Path::new(&drive.endpoint().path).join(".s3lite.sys/config").join(document).exists()
    })
}

async fn import(server: &TestServer, file: &str, document: String) -> Reply {
    let mut zip = ZipBuf::new();
    zip.add(&path_join(&[IAM_ASSETS_DIR, file]), 0o600, Timestamp::now(), document.as_bytes()).unwrap();
    server.put("/api/v1/iam/import", zip.finish().unwrap()).await
}

#[tokio::test(flavor = "multi_thread")]
async fn an_access_key_with_a_dot_segment_is_refused() {
    let server = start_with_users("record-name-account").await;
    let body = r#"{"accessKey":"../spare/zz","secretKey":"spare-key-secret-1"}"#;

    let reply = send_as(&server, &Who::user("alice"), "PUT", "/api/v1/service-accounts", body).await;

    assert!(!stored(&server, "iam/spare/zz/identity.json"), "stored outside the folder: {}", reply.text());
    assert_eq!(reply.status, 400, "{}", reply.text());
}

// Each file of an import with the entry it holds, the place that entry would reach, and the list of the reply that
// names a failed entry (none: the import of the file fails as a whole).
fn imported_documents() -> [(&'static str, String, &'static str, Option<&'static str>); 7] {
    let user = r#"{"../spare/zz":{"secretKey":"spare-user-secret-1","status":"enabled"}}"#.to_string();
    let group = r#"{"../spare/zz":{"version":1,"members":[],"status":"enabled"}}"#.to_string();
    let account = r#"{"zz":{"parent":"alice","accessKey":"../spare/zz","secretKey":"spare-key-secret-1"}}"#.to_string();
    let mapping = r#"{"../spare/zz":{"version":1,"policy":"readwrite"}}"#.to_string();
    [
        (ALL_POLICIES_FILE, format!(r#"{{"../spare/zz":{POLICY}}}"#), "iam/spare/zz/policy.json", None),
        (ALL_USERS_FILE, user, "iam/spare/zz/identity.json", Some("users")),
        (ALL_GROUPS_FILE, group, "iam/spare/zz/members.json", Some("groups")),
        (ALL_SVC_ACCTS_FILE, account, "iam/spare/zz/identity.json", Some("serviceAccounts")),
        (USER_POLICY_MAPPINGS_FILE, mapping.clone(), "iam/policydb/spare/zz.json", Some("userPolicies")),
        (GROUP_POLICY_MAPPINGS_FILE, mapping.clone(), "iam/policydb/spare/zz.json", Some("groupPolicies")),
        (STS_USER_POLICY_MAPPINGS_FILE, mapping, "iam/policydb/spare/zz.json", Some("stsPolicies")),
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn an_import_stores_no_record_under_a_name_with_a_dot_segment() {
    let server = start_with_users("record-name-import").await;
    let mut wrong = Vec::new();

    for (file, document, path, failed) in imported_documents() {
        let reply = import(&server, file, document).await;
        let refused = match failed {
            None => reply.status == 400,
            Some(list) => reply.status == 200 && !reply.json()["failed"][list].is_null(),
        };
        if !refused || stored(&server, path) {
            wrong.push(format!("{file}: {} {}", reply.status, reply.text()));
        }
    }

    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_access_key_with_no_segment_is_refused() {
    let server = start_with_users("record-name-empty").await;
    let body = r#"{"accessKey":"///","secretKey":"spare-key-secret-1"}"#;

    let reply = send_as(&server, &Who::user("alice"), "PUT", "/api/v1/service-accounts", body).await;

    assert!(!stored(&server, "iam/service-accounts/identity.json"), "stored at the root: {}", reply.text());
    assert_eq!(reply.status, 400, "{}", reply.text());
}

// Records that earlier versions could write at the root of a folder of the IAM do not stop the load of the others.
#[tokio::test(flavor = "multi_thread")]
async fn a_stored_record_at_the_root_of_its_folder_does_not_stop_the_load() {
    let server = start_with_users("record-name-root").await;
    let (ctx, store) = (Ctx::background(), iam_system(&server.app.iam).store());
    let secret = auth::generate_credentials().1;
    let identity = new_user_identity(auth::create_credentials("zz-root", &secret).unwrap());
    let group = new_group_info(Vec::new());
    let policy = new_policy_doc(serde_json::from_str(POLICY).unwrap());
    let mapping = new_mapped_policy("readwrite");

    let records = &store.iam_storage_api;
    for path in ["users/identity.json", "service-accounts/identity.json", "sts/identity.json"] {
        records.save_iam_config(&ctx, &identity, &format!("config/iam/{path}"), Vec::new()).await.unwrap();
    }
    records.save_iam_config(&ctx, &group, "config/iam/groups/members.json", Vec::new()).await.unwrap();
    records.save_iam_config(&ctx, &policy, "config/iam/policies/policy.json", Vec::new()).await.unwrap();
    records.save_iam_config(&ctx, &mapping, "config/iam/policydb/users/.json", Vec::new()).await.unwrap();

    store.load_iam_cache(&ctx, false).await.expect("the load");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_access_key_with_a_slash_is_still_accepted() {
    let server = start_with_users("record-name-slash").await;
    let body = r#"{"accessKey":"team/key01","secretKey":"team-key-secret-1"}"#;

    let reply = send_as(&server, &Who::user("alice"), "PUT", "/api/v1/service-accounts", body).await;

    assert_eq!(reply.status, 200, "{}", reply.text());
    assert!(stored(&server, "iam/service-accounts/team/key01/identity.json"));
}

// A doubled or closing "/" leads to the folder of the key without it, as on the original server; a new account does
// not take the place of the stored one.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_that_leads_to_the_folder_of_another_account_does_not_replace_it() {
    let server = start_with_users("record-name-collapse").await;
    let account = |key: &str, secret: &str| format!(r#"{{"accessKey":"{key}","secretKey":"{secret}"}}"#);
    let first = account("team/key01", "team-key-secret-1");
    let second = account("team/key01/", "team-key-secret-2");

    let created = send_as(&server, &Who::user("alice"), "PUT", "/api/v1/service-accounts", &first).await;
    let replaced = send_as(&server, &Who::user("alice"), "PUT", "/api/v1/service-accounts", &second).await;

    assert_eq!(created.status, 200, "{}", created.text());
    assert_ne!(replaced.status, 200, "{}", replaced.text());
}
