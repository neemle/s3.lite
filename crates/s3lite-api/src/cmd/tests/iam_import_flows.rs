//! The IAM import of the admin API for what the transfer tests leave out: archives that cannot be read, documents that are no
//! JSON, users and groups of every kind, and the import into a server with the LDAP identity, which keeps what the directory
//! knows.
use axum::http::header;
use crate::cmd::admin_handlers_users::{
    ALL_GROUPS_FILE, ALL_POLICIES_FILE, ALL_SVC_ACCTS_FILE, ALL_USERS_FILE,
    GROUP_POLICY_MAPPINGS_FILE, IAM_ASSETS_DIR, STS_USER_POLICY_MAPPINGS_FILE,
    USER_POLICY_MAPPINGS_FILE,
};
use crate::cmd::tests::identity_world::{READ_POLICY, Who, assume_role, service_account, start_with_users};
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::hubs::iam::ldap;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{
    DataUsageCacheIO, IamStoreSlots, PoolDecommissionControl, accounts, document, groups, service,
};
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
use crate::cmd::rest_kit::ZipBuf;
use s3lite_testkit::ldap_server::fake::{Out, Server as LdapServer};
use s3lite_testkit::ldap_server::standard_directory::{self, ALICE, BOB, GROUPS, PEOPLE, SVC_DN, SVC_PW};
use s3lite_time::Timestamp;
use serde_json::json;

fn zip_of(files: &[(&str, String)]) -> Vec<u8> {
    let mut zip = ZipBuf::new();
    for (file, document) in files {
        zip.add(&path_join(&[IAM_ASSETS_DIR, file]), 0o600, Timestamp::now(), document.as_bytes()).unwrap();
    }
    zip.finish().unwrap()
}

/// The positions of a signature (a local file header `PK 3 4` or a central directory header `PK 1 2`) in an archive.
fn positions_of(archive: &[u8], signature: [u8; 4]) -> Vec<usize> {
    archive.windows(4).enumerate().filter(|(_, window)| *window == signature).map(|(position, _)| position).collect()
}

/// The archive with the compression method of every entry set to a number (in the local and the central headers).
fn with_compression_method(mut archive: Vec<u8>, method: u16) -> Vec<u8> {
    let local = positions_of(&archive, *b"PK\x03\x04").into_iter().map(|position| position + 8);
    let central = positions_of(&archive, *b"PK\x01\x02").into_iter().map(|position| position + 10);
    for position in local.chain(central).collect::<Vec<_>>() {
        archive[position..position + 2].copy_from_slice(&method.to_le_bytes());
    }
    archive
}

/// The archive with every entry marked as encrypted (in the local and the central headers): it cannot be opened without a password.
fn with_encrypted_entries(mut archive: Vec<u8>) -> Vec<u8> {
    let local = positions_of(&archive, *b"PK").into_iter().map(|position| position + 6);
    let central = positions_of(&archive, *b"PK").into_iter().map(|position| position + 8);
    for position in local.chain(central).collect::<Vec<_>>() {
        archive[position] |= 1;
    }
    archive
}

/// The archive with a byte of the data of its first entry changed.
fn with_damaged_data(mut archive: Vec<u8>) -> Vec<u8> {
    let header = positions_of(&archive, *b"PK\x03\x04")[0];
    let name_length = usize::from(u16::from_le_bytes([archive[header + 26], archive[header + 27]]));
    let extra_length = usize::from(u16::from_le_bytes([archive[header + 28], archive[header + 29]]));
    let data = header + 30 + name_length + extra_length;
    archive[data + 1] ^= 0xff;
    archive
}

async fn import(server: &TestServer, files: &[(&str, String)]) -> Reply {
    server.put("/api/v1/iam/import", zip_of(files)).await
}

#[tokio::test(flavor = "multi_thread")]
async fn an_archive_that_cannot_be_read_is_refused_as_a_request_that_is_not_valid() {
    let server = start_with_users("import-damaged").await;
    let archive = zip_of(&[(ALL_POLICIES_FILE, "{}".to_string())]);
    let unsupported = server.put("/api/v1/iam/import", with_compression_method(archive.clone(), 99)).await;
    assert_eq!(unsupported.status, 400, "{}", unsupported.text());
    assert!(unsupported.text().contains("policies.json"), "{}", unsupported.text());
    let encrypted = server.put("/api/v1/iam/import", with_encrypted_entries(archive)).await;
    assert_eq!(encrypted.status, 400, "{}", encrypted.text());
    assert!(encrypted.text().contains("policies.json"), "{}", encrypted.text());
    let damaged = server.put("/api/v1/iam/import", with_damaged_data(zip_of(&[(ALL_POLICIES_FILE, json!({"readonly2": serde_json::from_str::<serde_json::Value>(READ_POLICY).unwrap()}).to_string())]))).await;
    assert_eq!(damaged.status, 400, "{}", damaged.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn every_document_of_an_import_must_be_json_of_its_kind() {
    let server = start_with_users("import-json").await;
    for file in [ALL_USERS_FILE, ALL_GROUPS_FILE, ALL_SVC_ACCTS_FILE, USER_POLICY_MAPPINGS_FILE, GROUP_POLICY_MAPPINGS_FILE, STS_USER_POLICY_MAPPINGS_FILE] {
        let imported = import(&server, &[(file, "not json".to_string())]).await;
        assert_eq!(imported.status, 400, "{file}: {}", imported.text());
        assert!(imported.text().contains(file), "{file}: {}", imported.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_that_is_a_temporary_or_service_account_is_not_imported_as_a_user() {
    let server = start_with_users("import-users").await;
    let temp = assume_role(&server, &Who::user("alice"), None).await;
    let service = service_account(&server, &Who::user("alice"), json!({})).await;
    for key in [&temp.access_key, &service.access_key] {
        let users = json!({key: {"secretKey": "another-secret-1", "status": "enabled"}}).to_string();
        let imported = import(&server, &[(ALL_USERS_FILE, users)]).await;
        assert_eq!(imported.status, 403, "{key}: {}", imported.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_imported_group_has_its_members_and_the_status_it_was_exported_with() {
    let server = start_with_users("import-groups").await;
    let groups = json!({
        "off": {"version": 1, "status": "disabled", "members": ["alice"]},
        "on": {"version": 1, "status": "enabled", "members": ["bob"]},
        "unknown": {"version": 1, "status": "whatever", "members": []},
        "ghosts": {"version": 1, "status": "enabled", "members": ["nobody-here"]},
    })
    .to_string();
    let imported = import(&server, &[(ALL_GROUPS_FILE, groups)]).await;
    assert_eq!(imported.status, 200, "{}", imported.text());
    let report = imported.json();
    let mut added: Vec<&str> = report["added"]["groups"].as_array().unwrap().iter().map(|name| name.as_str().unwrap()).collect();
    added.sort();
    assert_eq!(added, ["off", "on", "unknown"], "{report}");
    assert_eq!(report["failed"]["groups"][0]["name"], "ghosts", "a member that does not exist fails its group: {report}");
    assert_eq!(server.get("/api/v1/groups/off").await.json()["status"], "disabled");
    assert_eq!(server.get("/api/v1/groups/on").await.json()["status"], "enabled");
}

fn ldap_identity_line(directory: &LdapServer) -> String {
    format!(
        "identity_ldap server_addr={} server_insecure=on lookup_bind_dn=\"{SVC_DN}\" lookup_bind_password={SVC_PW} user_dn_search_base_dn=\"{PEOPLE}\" user_dn_search_filter=\"(uid=%s)\" group_search_base_dn=\"{GROUPS}\" group_search_filter=\"(&(objectClass=groupOfNames)(member=%d))\"",
        directory.addr()
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn an_import_into_a_server_with_ldap_leaves_out_the_users_and_groups_the_directory_does_not_know() {
    let directory = LdapServer::dir(standard_directory::standard().user(BOB, "bobpw"));
    let server = TestServer::start_configured("import-ldap", &[ldap_identity_line(&directory)]).await;
    let group = format!("cn=devs,{GROUPS}");
    let files = [
        (STS_USER_POLICY_MAPPINGS_FILE, json!({ALICE: {"version": 0, "policy": "readonly"}, format!("uid=nobody,{PEOPLE}"): {"version": 0, "policy": "readonly"}}).to_string()),
        (GROUP_POLICY_MAPPINGS_FILE, json!({group.clone(): {"version": 0, "policy": "readwrite"}, format!("cn=nogroup,{GROUPS}"): {"version": 0, "policy": "readonly"}}).to_string()),
    ];
    let imported = import(&server, &files).await;
    assert_eq!(imported.status, 200, "{}", imported.text());
    let report = imported.json();
    assert_eq!(report["added"]["stsPolicies"], json!([{ALICE: ["readonly"]}]), "{report}");
    assert_eq!(report["added"]["groupPolicies"], json!([{group.clone(): ["readwrite"]}]), "{report}");
    assert_eq!(report["skipped"]["users"], json!([format!("uid=nobody,{PEOPLE}")]), "{report}");
    assert_eq!(report["skipped"]["groups"], json!([format!("cn=nogroup,{GROUPS}")]), "{report}");

    let accounts = json!({
        "ldapkey1": {"parent": ALICE, "accessKey": "ldapkey1", "secretKey": "ldapkey-secret-1", "claims": {"sa-policy": "inherited-policy", "ldapUser": ALICE}, "status": "on"},
        "ldapkey2": {"parent": format!("uid=nobody,{PEOPLE}"), "accessKey": "ldapkey2", "secretKey": "ldapkey-secret-2", "claims": {"sa-policy": "inherited-policy"}, "status": "on"},
    });
    let imported = import(&server, &[(ALL_SVC_ACCTS_FILE, accounts.to_string())]).await;
    assert_eq!(imported.status, 200, "{}", imported.text());
    let report = imported.json();
    assert_eq!(report["added"]["serviceAccounts"], json!(["ldapkey1"]), "{report}");
    assert_eq!(report["skipped"]["serviceAccounts"], json!(["ldapkey2"]), "{report}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_import_into_a_server_whose_directory_went_away_is_refused_for_what_needs_the_directory() {
    let directory = standard_directory::standard();
    let down = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let switch = down.clone();
    let ldap = LdapServer::plain(move |request| if switch.load(std::sync::atomic::Ordering::SeqCst) { vec![Out::Close] } else { directory.handle(request) });
    let server = TestServer::start_configured("import-ldap-down", &[ldap_identity_line(&ldap)]).await;
    down.store(true, std::sync::atomic::Ordering::SeqCst);
    let mapping = json!({ALICE: {"version": 0, "policy": "readonly"}}).to_string();
    let accounts = json!({"ldapkey1": {"parent": ALICE, "accessKey": "ldapkey1", "secretKey": "ldapkey-secret-1", "claims": {"sa-policy": "inherited-policy"}, "status": "on"}}).to_string();
    for (what, file, document) in [("the mappings of users", STS_USER_POLICY_MAPPINGS_FILE, mapping.clone()), ("the mappings of groups", GROUP_POLICY_MAPPINGS_FILE, mapping), ("the service accounts", ALL_SVC_ACCTS_FILE, accounts)] {
        let imported = import(&server, &[(file, document)]).await;
        assert_eq!(imported.status, 500, "{what}: {}", imported.text());
    }
}
