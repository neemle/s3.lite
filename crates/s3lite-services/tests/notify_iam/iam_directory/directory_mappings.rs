use s3lite_services::cmd::*;
use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use crate::common::ctx;
use crate::memory_etcd::MemoryEtcd;
use crate::server::{Setup, TestServer};
use s3lite_services::admin_types::SRSvcAccCreate;
use s3lite_services::internal::auth;
use s3lite_testkit::ldap_server::fake::{Dir, Op};
use s3lite_testkit::ldap_server::standard_directory;
use s3lite_testkit::ldap_server::standard_directory::{ALICE, BOB, GROUPS, PEOPLE, SVC_DN, SVC_PW};
use std::collections::HashMap;
use s3lite_time::Timestamp;
use std::time::Duration;
use crate::iam_directory::constants::{ADMINS, CAROL, DAVE, DEVS, ERIN, GROUP_FILTER, STALE_GROUP};
use crate::iam_directory::directory_node::DirectoryNode;
use crate::iam_directory::logins::Logins;

pub(super) fn identity_line(address: &str, bind_password: &str) -> String {
    format!(
        "identity_ldap server_addr={address} server_insecure=on lookup_bind_dn=\"{SVC_DN}\" lookup_bind_password={bind_password} \
         user_dn_search_base_dn=\"{PEOPLE}\" user_dn_search_filter=\"(uid=%s)\" group_search_base_dn=\"{GROUPS}\" group_search_filter=\"{GROUP_FILTER}\""
    )
}

async fn start_node(tag: &str, directory: Dir) -> DirectoryNode {
    let directory = LdapServer::dir(directory);
    let setup = Setup { pools: 1, config_lines: vec![identity_line(&directory.addr(), SVC_PW)], ..Default::default() };
    DirectoryNode { server: TestServer::start_with(tag, setup).await, directory }
}

fn create_request(parent: &str, groups: &[&str]) -> SRSvcAccCreate {
    SRSvcAccCreate { parent: parent.to_string(), groups: groups.iter().map(ToString::to_string).collect(), ..Default::default() }
}

fn requests(entries: &[(&str, SRSvcAccCreate)]) -> HashMap<String, SRSvcAccCreate> {
    entries.iter().map(|(access_key, request)| (access_key.to_string(), request.clone())).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_parents_and_groups_of_imported_service_accounts_are_normalized_against_the_directory() {
    let node = start_node("dir-keypairs", standard_directory::standard()).await;
    let iam = node.server.iam();
    let mut accounts = requests(&[
        ("plain", create_request("not-a-dn", &[])),
        ("mixed-case", create_request("UID=Alice,OU=People,DC=Example,DC=Org", &["CN=Devs,OU=Groups,DC=Example,DC=Org", "cn=nosuchgroup,ou=groups,dc=example,dc=org"])),
        ("exact", create_request(ALICE, &[ADMINS])),
        ("groups-only", create_request(ALICE, &["CN=Devs,OU=Groups,DC=Example,DC=Org"])),
        ("ghost", create_request("uid=ghost,ou=people,dc=example,dc=org", &[])),
        ("elsewhere", create_request("uid=alice,ou=people2,dc=example,dc=org", &[])),
    ]);

    let (mut skipped, error) = iam.normalize_ldap_access_keypairs(&ctx(), &mut accounts).await;

    assert!(error.is_none(), "{error:?}");
    skipped.sort();
    assert_eq!(skipped, vec!["elsewhere".to_string(), "ghost".to_string()], "a parent that is not in the directory or not under a user base DN is skipped");
    assert_eq!(accounts["plain"].parent, "not-a-dn", "a parent that is no DN is left alone");
    assert_eq!(accounts["mixed-case"].parent, ALICE, "the parent is replaced by its normalized DN");
    assert_eq!(accounts["mixed-case"].groups, vec![DEVS.to_string()], "the groups are normalized and a group that is not in the directory is dropped");
    assert_eq!(accounts["exact"].parent, ALICE);
    assert_eq!(accounts["exact"].groups, vec![ADMINS.to_string()], "what is normalized already stays as it is");
    assert_eq!(accounts["groups-only"].parent, ALICE);
    assert_eq!(accounts["groups-only"].groups, vec![DEVS.to_string()], "a request whose groups alone are not normalized is rewritten");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn imported_service_accounts_whose_dns_cannot_be_validated_make_the_import_fail_with_every_reason() {
    let directory = standard_directory::standard().fail_search(BOB, 0, 1).fail_search(DEVS, 0, 1);
    let node = start_node("dir-keypairs-errors", directory).await;
    let iam = node.server.iam();
    let mut accounts = requests(&[("fine", create_request("UID=Alice,OU=People,DC=Example,DC=Org", &[])), ("bad-parent", create_request(BOB, &[])), ("bad-group", create_request(ALICE, &[DEVS]))]);

    let (skipped, error) = iam.normalize_ldap_access_keypairs(&ctx(), &mut accounts).await;

    let message = error.expect("the validation failed").to_string();
    assert!(message.starts_with("errors validating LDAP DN:"), "{message}");
    assert!(message.contains("could not validate parent exists in LDAP directory"), "{message}");
    assert!(message.contains("could not validate group exists in LDAP directory"), "{message}");
    assert!(skipped.is_empty());
    assert_eq!(accounts["fine"].parent, "UID=Alice,OU=People,DC=Example,DC=Org", "nothing is replaced when the validation failed");
}

/// Both normalizations fail and leave what they were given as it was.
async fn assert_import_fails(iam: &IAMSys, what: &str) {
    let mut accounts = requests(&[("alice-key", create_request(ALICE, &[]))]);
    let (skipped, error) = iam.normalize_ldap_access_keypairs(&ctx(), &mut accounts).await;
    assert!(error.is_some() && skipped.is_empty(), "{what}: the service accounts are not imported");
    assert_eq!(accounts["alice-key"].parent, ALICE);
    let mut mappings = HashMap::from([(ALICE.to_string(), MappedPolicy::default())]);
    assert!(iam.normalize_ldap_mapping_import(&ctx(), false, &mut mappings).await.is_err(), "{what}: the mappings are not imported");
    assert!(mappings.contains_key(ALICE));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_directory_that_cannot_be_bound_to_or_reached_fails_the_import_before_any_dn_is_looked_at() {
    let node = start_node("dir-down", standard_directory::standard()).await;
    let iam = node.server.iam();
    let working_password = iam.ldap_config().read().ldap.lookup_bind_password.clone();

    iam.ldap_config().write().ldap.lookup_bind_password = "not-the-password".to_string();
    assert_import_fails(&iam, "the lookup user is refused").await;

    iam.ldap_config().write().ldap.lookup_bind_password = working_password;
    let closed_port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    iam.ldap_config().write().ldap.server_addr = format!("127.0.0.1:{closed_port}");
    assert_import_fails(&iam, "the directory is down").await;
}

pub(super) fn mapped(policies: &str) -> MappedPolicy {
    MappedPolicy { policies: policies.to_string(), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn imported_policy_mappings_are_keyed_by_the_normalized_dn_and_mappings_of_the_same_dn_are_merged() {
    let node = start_node("dir-mappings", standard_directory::standard()).await;
    let iam = node.server.iam();
    let mut users = HashMap::from([
        ("not a dn".to_string(), mapped("readonly")),
        ("UID=Alice,OU=People,DC=Example,DC=Org".to_string(), mapped("readwrite")),
        (BOB.to_string(), mapped("readonly")),
        ("uid=ghost,ou=people,dc=example,dc=org".to_string(), mapped("readonly")),
        ("UID=Carol,OU=People,DC=Example,DC=Org".to_string(), mapped("diagnostics")),
        ("uid=carol, ou=people, dc=example, dc=org".to_string(), mapped("diagnostics")),
    ]);

    let skipped = iam.normalize_ldap_mapping_import(&ctx(), false, &mut users).await.expect("the mappings are valid");

    assert_eq!(skipped, vec!["uid=ghost,ou=people,dc=example,dc=org".to_string()], "a DN that is not in the directory is skipped");
    let mut keys: Vec<&str> = users.keys().map(String::as_str).collect();
    keys.sort_unstable();
    let mut expected = vec!["not a dn", "uid=ghost,ou=people,dc=example,dc=org", BOB, ALICE, CAROL];
    expected.sort_unstable();
    assert_eq!(keys, expected, "the two spellings of carol and the one of alice are keyed by their normalized DNs");
    assert_eq!(users[ALICE].policies, "readwrite", "the policies follow the key");
    assert_eq!(users[CAROL].policies, "diagnostics", "two spellings of one DN with the same policies are one mapping");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn imported_group_mappings_are_normalized_like_user_mappings() {
    let node = start_node("dir-group-mappings", standard_directory::standard()).await;
    let iam = node.server.iam();
    let mut groups = HashMap::from([("CN=Devs,OU=Groups,DC=Example,DC=Org".to_string(), mapped("readonly")), (ADMINS.to_string(), mapped("readwrite"))]);

    let skipped = iam.normalize_ldap_mapping_import(&ctx(), true, &mut groups).await.expect("the mappings are valid");

    assert!(skipped.is_empty());
    assert_eq!(groups[DEVS].policies, "readonly");
    assert_eq!(groups[ADMINS].policies, "readwrite");
    assert_eq!(groups.len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mappings_of_the_same_dn_with_different_policies_are_refused() {
    let node = start_node("dir-mappings-conflict", standard_directory::standard()).await;
    let iam = node.server.iam();
    let mut users = HashMap::from([("UID=Erin,OU=People,DC=Example,DC=Org".to_string(), mapped("readonly")), ("uid=erin, ou=people, dc=example, dc=org".to_string(), mapped("readwrite"))]);

    let error = iam.normalize_ldap_mapping_import(&ctx(), false, &mut users).await.expect_err("the policies of one DN disagree");

    assert!(error.to_string().contains("multiple DNs map to the same LDAP DN"), "{error}");
    assert!(error.to_string().contains(ERIN), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mappings_whose_dns_cannot_be_validated_make_the_import_fail() {
    let directory = standard_directory::standard().fail_search(BOB, 0, 1);
    let node = start_node("dir-mappings-errors", directory).await;
    let iam = node.server.iam();
    let mut users = HashMap::from([(BOB.to_string(), mapped("readonly")), (ALICE.to_string(), mapped("readonly"))]);

    let error = iam.normalize_ldap_mapping_import(&ctx(), false, &mut users).await.expect_err("one DN cannot be validated");

    assert!(error.to_string().starts_with("errors validating LDAP DN:"), "{error}");
    assert!(error.to_string().contains(&format!("could not validate `{BOB}` exists in LDAP directory")), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_users_from_a_directory_groups_cannot_be_changed_from_the_inside() {
    let node = start_node("dir-groups", standard_directory::standard()).await;
    let iam = node.server.iam();

    let (_, removal) = iam.remove_users_from_group(&ctx(), "devs", vec!["alice".to_string()]).await;
    assert_eq!(removal.expect_err("refused").to_string(), IamError::IAMActionNotAllowed.to_string());
    let status = iam.set_group_status(&ctx(), "devs", false).await;
    assert_eq!(status.expect_err("refused").to_string(), IamError::IAMActionNotAllowed.to_string());
}

/// A service account of the directory user `parent`, as the login of that user makes it: its token names the user.
async fn directory_service_account(iam: &IAMSys, access_key: &str, parent: &str, groups: &[&str], names_the_user: bool) {
    let mut claims = serde_json::Map::new();
    if names_the_user {
        claims.insert("ldapUsername".to_string(), serde_json::json!(parent.trim_start_matches("uid=").split(',').next().unwrap_or_default()));
        claims.insert("ldapActualUser".to_string(), serde_json::json!(parent));
    }
    let options = NewServiceAccountOpts { access_key: access_key.to_string(), secret_key: format!("{access_key}-secret-key"), claims, ..Default::default() };
    iam.new_service_account(&ctx(), parent, groups.iter().map(ToString::to_string).collect(), options).await.expect("the service account");
}

/// The service accounts a cluster held for directory users: stale and current groups, no name, foreign and local users.
async fn seed_service_accounts(iam: &IAMSys) {
    directory_service_account(iam, "svc-alice", ALICE, &[STALE_GROUP], true).await;
    directory_service_account(iam, "svc-alice-current", ALICE, &[ADMINS, DEVS], true).await;
    directory_service_account(iam, "svc-carol", CAROL, &[DEVS], true).await;
    directory_service_account(iam, "svc-bob-unnamed", BOB, &[STALE_GROUP], false).await;
    directory_service_account(iam, "svc-outsider", "uid=zed,ou=other,dc=example,dc=org", &[STALE_GROUP], true).await;
    directory_service_account(iam, "svc-local", "local-user", &[STALE_GROUP], true).await;
    let mut empty_dn_claims = serde_json::Map::new();
    empty_dn_claims.insert("ldapUsername".to_string(), serde_json::json!("dave"));
    empty_dn_claims.insert("ldapActualUser".to_string(), serde_json::json!(""));
    let empty_dn = NewServiceAccountOpts { access_key: "svc-dave-empty-dn".into(), secret_key: "svc-dave-empty-dn-secret".into(), claims: empty_dn_claims, ..Default::default() };
    iam.new_service_account(&ctx(), DAVE, vec![STALE_GROUP.to_string()], empty_dn).await.expect("the service account");
}

/// The IAM data of a cluster that held directory users, in an etcd that the node under test starts from.
pub(super) async fn etcd_with_directory_accounts() -> (MemoryEtcd, Logins) {
    let etcd = MemoryEtcd::new();
    let before = TestServer::start_with("dir-before", Setup { pools: 1, etcd: Some(etcd.client("s3lite/")), ..Default::default() }).await;
    let iam = before.iam();
    seed_service_accounts(&iam).await;
    let logins = Logins {
        alice: store_login(&iam, ALICE, &[]).await,
        erin: store_login(&iam, ERIN, &[]).await,
        // a login whose token claims the kind of a service account, signed by the root user as the logins are
        bob_as_service_account: store_login(&iam, BOB, &[("sa-policy", serde_json::json!("inherited-policy"))]).await,
    };
    (etcd, logins)
}

/// Stores a login of the directory user `parent`: its token names the user, and its groups are out of date.
async fn store_login(iam: &IAMSys, parent: &str, claims: &[(&str, serde_json::Value)]) -> String {
    let user_name = parent.trim_start_matches("uid=").split(',').next().unwrap_or_default();
    let mut all_claims = vec![("ldapUsername", serde_json::json!(user_name)), ("ldapActualUser", serde_json::json!(parent))];
    all_claims.extend(claims.iter().cloned());
    let mut login = login_credentials(parent, &all_claims);
    login.groups = vec![STALE_GROUP.to_string()];
    let key = login.access_key.clone();
    iam.set_temp_user(&ctx(), &key, login, "").await.unwrap_or_else(|error| panic!("the login of {parent} with {claims:?} is stored: {error}"));
    key
}

/// A temporary credential of `parent` valid for an hour, whose token carries the claims of a login.
fn login_credentials(parent: &str, claims: &[(&str, serde_json::Value)]) -> auth::Credentials {
    let mut token_claims = serde_json::Map::new();
    token_claims.insert("exp".to_string(), serde_json::json!((Timestamp::now() + Duration::from_secs(3600)).unix()));
    token_claims.insert("parent".to_string(), serde_json::json!(parent));
    for (name, value) in claims {
        token_claims.insert(name.to_string(), value.clone());
    }
    let mut credentials = auth::get_new_credentials_with_metadata(&mut token_claims, crate::server::ROOT_SECRET_KEY).expect("credentials");
    credentials.parent_user = parent.to_string();
    credentials
}

pub(super) fn directory_without_carol() -> Dir {
    let mut directory = standard_directory::standard();
    directory.entries.retain(|entry| !entry.dn.starts_with("uid=carol,"));
    directory
}

/// Starts a node over `etcd` that refreshes its IAM every second; the directory server stays up with it.
pub(super) async fn start_refreshing_node(tag: &str, etcd: &MemoryEtcd, directory: Dir) -> DirectoryNode {
    let directory = LdapServer::dir(directory);
    let setup = Setup { pools: 1, etcd: Some(etcd.client("s3lite/")), refresh_interval: Some(Duration::from_secs(1)), config_lines: vec![identity_line(&directory.addr(), SVC_PW)], ..Default::default() };
    DirectoryNode { server: TestServer::start_with(tag, setup).await, directory }
}
