//! The questions admins ask of the policy mappings: which users, groups and policies are tied together.
use crate::common::{READ_DATA_POLICY, WRITE_DATA_POLICY, ctx, policy_of, user_request};
use crate::server::TestServer;
use s3lite_services::admin_types::PolicyEntitiesQuery;
use s3lite_erasure::env::EngineHost;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::hubs::iam::{
    GroupAdministration, PolicyAdministration, PolicyAssignment, PolicyEntityQueries,
    ServiceAccountAdministration, TemporaryCredentials, UserAdministration,
};
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::{ObjectIO, iam, policies};
use s3lite_service_core::cmd::hub_ports::PoolDecommissionControl;
use s3lite_service_core::cmd::request_auth_types::account;
use s3lite_types::reloc::iam::{NewServiceAccountOpts, REG_USER, STS_USER};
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

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

fn key<'a>(name: &'a str, is_group: bool) -> MappedPolicyKey<'a> {
    MappedPolicyKey { name, user_type: REG_USER, is_group }
}

async fn mapped_server(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    let iam = server.iam();
    let ctx = ctx();
    iam.set_policy(&ctx, "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    iam.set_policy(&ctx, "write-data", policy_of(WRITE_DATA_POLICY)).await.unwrap();
    for user in ["alice", "bob"] {
        iam.create_user(&ctx, user, user_request(&format!("{user}-secret-key"))).await.unwrap();
    }
    iam.add_users_to_group(&ctx, "devs", names(&["alice", "bob"])).await.unwrap();
    iam.policy_db_set(&ctx, key("alice", false), "read-data").await.unwrap();
    iam.policy_db_set(&ctx, key("devs", true), "write-data").await.unwrap();
    server
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_mappings_are_listed_by_user_by_group_and_by_policy() {
    let server = mapped_server("entities-query").await;
    let iam = server.iam();
    let ctx = ctx();

    let by_user = iam.query_policy_entities(&ctx, PolicyEntitiesQuery { users: names(&["alice", "bob", "nobody"]), ..Default::default() }).await.unwrap();
    assert_eq!(by_user.user_mappings.len(), 2, "bob has no mapping of his own but belongs to a group that has one: {:?}", by_user.user_mappings);
    let alice = by_user.user_mappings.iter().find(|entities| entities.user == "alice").unwrap();
    assert_eq!(alice.policies, Some(names(&["read-data"])));
    assert_eq!(alice.member_of_mappings.as_ref().unwrap()[0].group, "devs");
    assert!(by_user.group_mappings.is_empty() && by_user.policy_mappings.is_empty());

    let by_group = iam.query_policy_entities(&ctx, PolicyEntitiesQuery { groups: names(&["devs", "nogroup"]), ..Default::default() }).await.unwrap();
    assert_eq!(by_group.group_mappings.len(), 1);
    assert_eq!(by_group.group_mappings[0].policies, names(&["write-data"]));

    let by_policy = iam.query_policy_entities(&ctx, PolicyEntitiesQuery { policy: names(&["read-data"]), ..Default::default() }).await.unwrap();
    assert_eq!(by_policy.policy_mappings.len(), 1);
    assert_eq!((by_policy.policy_mappings[0].policy.as_str(), by_policy.policy_mappings[0].users.clone()), ("read-data", names(&["alice"])));

    let everything = iam.query_policy_entities(&ctx, PolicyEntitiesQuery::default()).await.unwrap();
    let policies: Vec<&str> = everything.policy_mappings.iter().map(|entities| entities.policy.as_str()).collect();
    assert_eq!(policies, ["read-data", "write-data"]);
    assert_eq!(everything.policy_mappings[1].groups, names(&["devs"]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_parent_users_of_service_accounts_and_the_mappings_of_virtual_parents_are_listed() {
    let server = mapped_server("entities-parents").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.new_service_account(&ctx, "alice", Vec::new(), NewServiceAccountOpts::default()).await.unwrap();
    iam.policy_db_set(&ctx, MappedPolicyKey { name: "cn=virtual", user_type: STS_USER, is_group: false }, "read-data").await.unwrap();
    iam.new_service_account(&ctx, "alice", Vec::new(), NewServiceAccountOpts::default()).await.unwrap();

    let everything = iam.query_policy_entities(&ctx, PolicyEntitiesQuery::default()).await.unwrap();
    let read = &everything.policy_mappings[0];
    assert_eq!(read.policy, "read-data");
    assert!(read.users.contains(&"alice".to_string()) && read.users.contains(&"cn=virtual".to_string()), "{:?}", read.users);
    let by_virtual = iam.query_policy_entities(&ctx, PolicyEntitiesQuery { users: names(&["cn=virtual"]), ..Default::default() }).await.unwrap();
    assert_eq!(by_virtual.user_mappings[0].policies, Some(names(&["read-data"])));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_users_that_can_reach_a_bucket_are_listed_with_their_policies_and_groups() {
    let server = mapped_server("entities-bucket").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.new_service_account(&ctx, "alice", Vec::new(), NewServiceAccountOpts::default()).await.unwrap();
    iam.add_users_to_group(&ctx, "readers", names(&["bob"])).await.unwrap();
    iam.policy_db_set(&ctx, key("readers", true), "read-data").await.unwrap();

    assert!(iam.list_bucket_users(&ctx, "").await.is_err(), "a bucket is needed");
    let users = iam.list_bucket_users(&ctx, "data").await.unwrap();
    assert_eq!(users["alice"].policy_name, "read-data", "the write policy names only the objects of the bucket");
    assert_eq!(users["alice"].member_of, names(&["devs"]));
    assert_eq!(users.len(), 1, "service accounts are not listed, and a user without a policy of its own is not either: {:?}", users.keys().collect::<Vec<_>>());
    iam.policy_db_set(&ctx, key("bob", false), "write-data").await.unwrap();
    let users = iam.list_bucket_users(&ctx, "data").await.unwrap();
    assert_eq!(users["bob"].policy_name, "read-data", "with a policy of its own, the policies of its groups count too");
    assert_eq!(users["bob"].member_of, names(&["devs", "readers"]));
    assert!(iam.list_bucket_users(&ctx, "other").await.unwrap().is_empty(), "no policy names that bucket");
    iam.set_user_status(&ctx, "bob", s3lite_services::admin_types::ACCOUNT_DISABLED).await.unwrap();
    assert_eq!(iam.list_bucket_users(&ctx, "data").await.unwrap()["bob"].status, s3lite_services::admin_types::ACCOUNT_DISABLED, "a disabled user is listed as disabled");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn information_about_a_user_is_refused_for_accounts_that_are_no_users() {
    let server = mapped_server("entities-info").await;
    let iam = server.iam();
    let ctx = ctx();
    let (account, _) = iam.new_service_account(&ctx, "alice", Vec::new(), NewServiceAccountOpts::default()).await.unwrap();
    assert!(iam.get_user_info(&ctx, "").await.is_err());
    let info = iam.get_user_info(&ctx, "alice").await.unwrap();
    assert_eq!(info.policy_name, "read-data");
    assert_eq!(info.member_of, names(&["devs"]));
    assert!(iam.get_user_info(&ctx, &account.access_key).await.is_err(), "a service account is no user");
    let temporary = crate::iam_accounts::temporary_credentials("alice", &[]);
    iam.set_temp_user(&ctx, &temporary.access_key, temporary.clone(), "").await.unwrap();
    assert!(iam.get_user_info(&ctx, &temporary.access_key).await.is_err(), "a temporary credential is no user");
    assert!(iam.set_user_status(&ctx, &account.access_key, s3lite_services::admin_types::ACCOUNT_DISABLED).await.is_err(), "the status of a service account is edited through its own call");
    assert!(iam.set_user_status(&ctx, "alice", s3lite_services::admin_types::AccountStatus::from("dormant")).await.is_err(), "an unknown status");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_policy_a_peer_stored_is_loaded_when_it_is_asked_for() {
    let server = mapped_server("entities-merge").await;
    let iam = server.iam();
    let meta = server.app.cells.rt.sys_dirs().meta().to_string();
    server.put_object(&meta, "config/iam/policies/from-peer/policy.json", br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:ListBucket"],"Resource":["arn:aws:s3:::data"]}]}"#).await;
    assert!(iam.info_policy("from-peer").is_err(), "the cache has not seen it");
    assert_eq!(iam.current_policies("read-data,from-peer,nowhere").await.unwrap(), "read-data,from-peer");
    let info = iam.info_policy("from-peer").unwrap();
    assert!(!info.create_date.is_zero(), "a record of the old kind takes the time of its file as its dates");
    server.put_object(&meta, "config/iam/policies/damaged/policy.json", b"{not json").await;
    assert!(iam.current_policies("damaged").await.is_err(), "a policy that cannot be read is no absent policy");
    assert!(iam.get_combined_policy(&names(&["read-data", "from-peer"])).await.is_ok());
}
