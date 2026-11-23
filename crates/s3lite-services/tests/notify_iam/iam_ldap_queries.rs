//! What IAM answers about the users and the policy mappings of a directory (LDAP) node: the users that hold a mapping, the
//! entities a query finds under the normalized DNs, what a node without a directory refuses, and the account status that
//! only a node with built-in users can change.
use crate::common::ctx;
use crate::server::{Setup, TestServer};
use s3lite_services::admin_types::{ACCOUNT_ENABLED, AddOrUpdateUserReq, PolicyAssociationReq, PolicyEntitiesQuery};
use s3lite_iam::{IAMSys, new_iam_sys_with};
use s3lite_ports::hubs::iam::{LdapDirectory, PolicyAssignment, PolicyEntityQueries, UserAdministration};
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_service_core::cmd::{AuthCtx, iam, policy};
use s3lite_types::domain::types::typed_errors::{IamError, PeerError};
use s3lite_types::reloc::iam::REG_USER;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use s3lite_testkit::ldap_server::standard_directory::{self, ALICE, BOB, GROUPS, PEOPLE, SVC_DN, SVC_PW};
use std::sync::Arc;

const GROUP_FILTER: &str = "(&(objectClass=groupOfNames)(member=%d))";
const DEVS: &str = "cn=devs,ou=groups,dc=example,dc=org";

fn identity_line(address: &str) -> String {
    format!(
        "identity_ldap server_addr={address} server_insecure=on lookup_bind_dn=\"{SVC_DN}\" lookup_bind_password={SVC_PW} \
         user_dn_search_base_dn=\"{PEOPLE}\" user_dn_search_filter=\"(uid=%s)\" group_search_base_dn=\"{GROUPS}\" group_search_filter=\"{GROUP_FILTER}\""
    )
}

/// A node whose IAM takes its users from the directory server that stays up with it.
async fn directory_node(tag: &str) -> (TestServer, LdapServer) {
    let directory = LdapServer::dir(standard_directory::standard());
    let setup = Setup { pools: 1, config_lines: vec![identity_line(&directory.addr())], ..Default::default() };
    (TestServer::start_with(tag, setup).await, directory)
}

fn association(user: &str, group: &str, policy: &str) -> PolicyAssociationReq {
    PolicyAssociationReq { policies: vec![policy.to_string()], user: user.to_string(), group: group.to_string(), ..Default::default() }
}

async fn attach(iam: &IAMSys, user: &str, group: &str, policy: &str) {
    iam.policy_db_update_ldap(&ctx(), true, association(user, group, policy)).await.unwrap_or_else(|error| panic!("{policy} attached to {user}{group}: {error:#}"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_users_that_hold_a_policy_mapping_are_listed_by_their_normalized_dns() {
    let (server, _directory) = directory_node("ldap-list").await;
    let iam = server.iam();
    attach(&iam, "alice", "", "readonly").await;
    attach(&iam, "bob", "", "readwrite").await;
    attach(&iam, "", DEVS, "diagnostics").await;

    let users = iam.list_ldap_users(&ctx()).await.expect("the users");

    assert_eq!(users[ALICE].policy_name, "readonly");
    assert_eq!(users[BOB].policy_name, "readwrite");
    assert!(users.keys().all(|dn| dn.contains(PEOPLE)), "the group mapping is no user: {users:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_without_a_directory_or_without_iam_refuses_the_directory_queries() {
    let server = TestServer::start("ldap-refused").await;
    let iam = server.iam();

    let listed = iam.list_ldap_users(&ctx()).await.unwrap_err();
    assert_eq!(listed.to_string(), IamError::IAMActionNotAllowed.to_string());
    let queried = iam.query_ldap_policy_entities(&ctx(), PolicyEntitiesQuery::default()).await.unwrap_err();
    assert_eq!(queried.to_string(), IamError::IAMActionNotAllowed.to_string());

    let idle = Arc::new(new_iam_sys_with(AuthCtx::of(server.app)));
    assert!(s3lite_errkit::has(&idle.list_ldap_users(&ctx()).await.unwrap_err(), &PeerError::ServerNotInitialized));
    assert!(s3lite_errkit::has(&idle.query_ldap_policy_entities(&ctx(), PolicyEntitiesQuery::default()).await.unwrap_err(), &PeerError::ServerNotInitialized));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_query_finds_the_mappings_of_the_users_and_groups_under_their_normalized_dns() {
    let (server, _directory) = directory_node("ldap-query").await;
    let iam = server.iam();
    attach(&iam, "alice", "", "readonly").await;
    attach(&iam, "", DEVS, "diagnostics").await;

    let query = PolicyEntitiesQuery { users: vec!["UID=Alice,OU=People,DC=Example,DC=Org".to_string(), "uid=ghost,ou=people,dc=example,dc=org".to_string()], groups: vec!["CN=Devs,OU=Groups,DC=Example,DC=Org".to_string()], policy: Vec::new() };
    let found = iam.query_ldap_policy_entities(&ctx(), query).await.expect("the entities");

    let alice = found.user_mappings.iter().find(|entry| entry.user == ALICE).expect("alice under her normalized DN");
    assert_eq!(alice.policies.as_deref(), Some(&["readonly".to_string()][..]));
    let devs = found.group_mappings.iter().find(|entry| entry.group == DEVS).expect("the group under its normalized DN");
    assert_eq!(devs.policies, vec!["diagnostics".to_string()]);

    let by_policy = PolicyEntitiesQuery { policy: vec!["readonly".to_string()], ..Default::default() };
    let found = iam.query_ldap_policy_entities(&ctx(), by_policy).await.expect("the entities of the policy");
    assert_eq!(found.policy_mappings.len(), 1);
    assert_eq!(found.policy_mappings[0].users, vec![ALICE.to_string()]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_builtin_query_of_a_directory_node_leaves_out_the_directory_entities() {
    let (server, _directory) = directory_node("ldap-builtin-query").await;
    let iam = server.iam();
    attach(&iam, "alice", "", "readonly").await;
    iam.create_user(&ctx(), "local-user", AddOrUpdateUserReq { secret_key: "local-user-secret".to_string(), policy: String::new(), status: ACCOUNT_ENABLED }).await.expect("a built-in user");
    iam.policy_db_set(&ctx(), MappedPolicyKey { name: "local-user", user_type: REG_USER, is_group: false }, "readonly").await.expect("the mapping");

    let found = iam.query_policy_entities(&ctx(), PolicyEntitiesQuery { policy: vec!["readonly".to_string()], ..Default::default() }).await.expect("the entities");

    let users: Vec<&String> = found.policy_mappings.iter().flat_map(|entry| entry.users.iter()).collect();
    assert!(users.iter().any(|user| user.as_str() == "local-user"), "{users:?}");
    assert!(!users.iter().any(|user| user.as_str() == ALICE), "the directory user is not a built-in one: {users:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_node_with_builtin_users_can_change_the_status_of_an_account() {
    let (server, _directory) = directory_node("ldap-status").await;
    let refused = server.iam().set_user_status(&ctx(), "alice", s3lite_services::admin_types::ACCOUNT_DISABLED).await.unwrap_err();
    assert_eq!(refused.to_string(), IamError::IAMActionNotAllowed.to_string());
}
