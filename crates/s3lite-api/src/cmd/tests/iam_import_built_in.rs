//! An IAM export of the original server holds the built-in policies in the form it can read: without their statements on
//! S3 Tables, so without any statement for some of them. Its import is those built-ins, not the removal of a policy.
use super::identity_world::start_with_users;
use crate::cmd::admin_handlers_users::constants::{ALL_POLICIES_FILE, IAM_ASSETS_DIR};
use crate::cmd::path_join;
use crate::cmd::rest_kit::ZipBuf;
use crate::pkg::policy::{DEFAULT_POLICIES, Statement};
use s3lite_time::Timestamp;
use serde_json::{Map, Value};

#[tokio::test(flavor = "multi_thread")]
async fn a_filtered_built_in_of_an_import_is_that_built_in() {
    let server = start_with_users("import-built-in").await;
    let mut documents = Map::new();
    for canned in DEFAULT_POLICIES.iter().filter(|canned| canned.definition.statements.iter().any(Statement::is_table)) {
        let mut readable = canned.definition.clone();
        readable.statements.retain(|statement| !statement.is_table());
        documents.insert(canned.name.clone(), serde_json::to_value(&readable).unwrap());
    }
    let names: Vec<String> = documents.keys().cloned().collect();
    let mut zip = ZipBuf::new();
    let document = Value::Object(documents).to_string();
    zip.add(&path_join(&[IAM_ASSETS_DIR, ALL_POLICIES_FILE]), 0o600, Timestamp::now(), document.as_bytes()).unwrap();

    let imported = server.put("/api/v1/iam/import", zip.finish().unwrap()).await;

    assert_eq!(imported.status, 200, "{}", imported.text());
    let report = imported.json();
    assert!(report["removed"]["policies"].as_array().is_none_or(Vec::is_empty), "{report}");
    for name in names {
        let stored = server.get(&format!("/api/v1/policies/{name}")).await;
        assert!(stored.text().contains("s3tables:*"), "{name}: {}", stored.text());
    }
}
