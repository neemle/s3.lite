//! Canned policies and the policy mappings of users and groups: creation, listing, attaching, detaching, deletion and the
//! decisions the IAM system takes with them.
use crate::common::{DENY_SECRET_POLICY, READ_DATA_POLICY, WRITE_DATA_POLICY, ctx, get_object, policy_of, put_object, text, user_request};
use crate::server::TestServer;
use s3lite_services::admin_types::PolicyAssociationReq;
use s3lite_iam::IamStoreSlots;
use s3lite_ports::hubs::iam::{
    GroupAdministration, IamPeerReload, PolicyAdministration, PolicyAssignment, RequestAuthorizer,
    UserAdministration,
};
use s3lite_ports::ports::iam::{IAMStorageAPI, MappedPolicyKey};
use s3lite_service_core::cmd::{BucketPolicyQueries, iam, policies};
use s3lite_service_core::cmd::hub_ports::IamPeerBroadcast;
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

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

fn user_key(name: &str) -> MappedPolicyKey<'_> {
    MappedPolicyKey { name, user_type: REG_USER, is_group: false }
}

fn group_key(name: &str) -> MappedPolicyKey<'_> {
    MappedPolicyKey { name, user_type: REG_USER, is_group: true }
}

async fn server_with_policies(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    let iam = server.iam();
    iam.set_policy(&ctx(), "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    iam.set_policy(&ctx(), "write-data", policy_of(WRITE_DATA_POLICY)).await.unwrap();
    iam.set_policy(&ctx(), "deny-secret", policy_of(DENY_SECRET_POLICY)).await.unwrap();
    iam.create_user(&ctx(), "alice", user_request("alice-secret-key")).await.unwrap();
    server
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_policy_is_created_described_listed_and_replaced() {
    let server = TestServer::start("policies-life").await;
    let iam = server.iam();
    let ctx = ctx();

    assert!(iam.set_policy(&ctx, "", policy_of(READ_DATA_POLICY)).await.is_err(), "a policy needs a name");
    assert!(iam.set_policy(&ctx, "empty", Default::default()).await.is_err(), "a blank policy is refused");
    let created = iam.set_policy(&ctx, "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    let info = iam.info_policy("read-data").unwrap();
    assert_eq!(info.policy_name, "read-data");
    assert!(String::from_utf8(info.policy).unwrap().contains("s3:GetObject"));
    assert_eq!(info.update_date, created);

    iam.set_policy(&ctx, "elsewhere", policy_of(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::other/*"]}]}"#)).await.unwrap();
    iam.set_policy(&ctx, "swapped", policy_of(READ_DATA_POLICY)).await.unwrap();
    iam.set_policy(&ctx, "swapped", policy_of(WRITE_DATA_POLICY)).await.unwrap();
    assert!(String::from_utf8(iam.info_policy("swapped").unwrap().policy).unwrap().contains("s3:PutObject"), "the policy was replaced");
    assert!(text(iam.info_policy("missing")).contains("canned policy does not exist"));
    assert!(iam.info_policy("").is_err());

    let all = iam.list_policies(&ctx, "").await.unwrap();
    assert!(all.contains_key("read-data") && all.contains_key("readonly") && all.contains_key("consoleAdmin"), "custom and built-in policies are listed");
    let for_bucket = iam.list_policies(&ctx, "data").await.unwrap();
    assert!(for_bucket.contains_key("read-data") && !for_bucket.contains_key("elsewhere"), "the policies that match the bucket: {:?}", for_bucket.keys().collect::<Vec<_>>());
    assert_eq!(iam.current_policies("read-data,readonly").await.unwrap(), "read-data,readonly");
    assert_eq!(iam.current_policies("read-data,missing").await.unwrap(), "read-data");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_policy_of_a_user_decides_what_the_user_may_do() {
    let server = server_with_policies("policies-user").await;
    let iam = server.iam();
    let ctx = ctx();

    assert!(!iam.is_allowed(get_object("alice", "data", "report.csv")).await, "no policy, no access");
    assert!(text(iam.policy_db_set(&ctx, user_key("alice"), "missing").await).contains("canned policy does not exist"));
    assert!(iam.policy_db_set(&ctx, user_key(""), "read-data").await.is_err());
    iam.policy_db_set(&ctx, user_key("alice"), "read-data").await.unwrap();

    assert!(iam.is_allowed(get_object("alice", "data", "report.csv")).await);
    assert!(!iam.is_allowed(put_object("alice", "data", "report.csv")).await);
    assert!(!iam.is_allowed(get_object("alice", "other", "report.csv")).await);
    let owner = s3lite_services::pkg::policy::Args { is_owner: true, ..put_object("root", "data", "x") };
    assert!(iam.is_allowed(owner).await, "the owner needs no policy");
    assert!(!iam.is_allowed(get_object("nobody", "data", "x")).await, "an unknown user has no policy");
    assert_eq!(iam.policy_db_get("alice", &[]).await.unwrap(), names(&["read-data"]));
    assert!(iam.policy_db_get("", &[]).await.is_err());
    assert!(iam.does_policy_allow("read-data", get_object("", "data", "x")).await);
    assert!(!iam.does_policy_allow("missing", get_object("", "data", "x")).await);
    assert!(iam.get_combined_policy(&names(&["read-data", "write-data"])).await.unwrap().is_allowed(&put_object("alice", "data", "x")));

    iam.policy_db_set(&ctx, user_key("alice"), "read-data,write-data").await.unwrap();
    assert!(iam.is_allowed(put_object("alice", "data", "x")).await);
    iam.policy_db_set(&ctx, user_key("alice"), "read-data,write-data,deny-secret").await.unwrap();
    assert!(iam.is_allowed(put_object("alice", "data", "x")).await);
    assert!(!iam.is_allowed(put_object("alice", "data", "secret/x")).await, "an explicit deny wins");
    iam.policy_db_set(&ctx, user_key("alice"), "").await.unwrap();
    assert!(!iam.is_allowed(get_object("alice", "data", "x")).await, "an empty policy removes the mapping");
    assert!(iam.policy_db_get("alice", &[]).await.unwrap().is_empty());
    iam.load_policy_mapping(&ctx, "alice", REG_USER, false).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn policies_are_attached_to_and_detached_from_users_and_groups() {
    let server = server_with_policies("policies-attach").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.add_users_to_group(&ctx, "devs", names(&["alice"])).await.unwrap();
    let request = |user: &str, group: &str, policies: &[&str]| PolicyAssociationReq { user: user.to_string(), group: group.to_string(), policies: names(policies), config_name: String::new() };

    let (_, added, effective) = iam.policy_db_update_builtin(&ctx, true, request("alice", "", &["read-data", "write-data"])).await.unwrap();
    assert_eq!((added, effective), (names(&["read-data", "write-data"]), names(&["read-data", "write-data"])));
    assert!(text(iam.policy_db_update_builtin(&ctx, true, request("alice", "", &["read-data"])).await).contains("no net effect"), "attaching what is attached");
    assert!(text(iam.policy_db_update_builtin(&ctx, false, request("alice", "", &["deny-secret"])).await).contains("no net effect"), "detaching what is not attached");
    assert!(text(iam.policy_db_update_builtin(&ctx, true, request("alice", "", &["missing"])).await).contains("canned policy does not exist"));
    assert!(text(iam.policy_db_update_builtin(&ctx, true, request("nobody", "", &["read-data"])).await).contains("does not exist"));
    assert!(iam.policy_db_update_builtin(&ctx, true, request("rootaccesskey", "", &["read-data"])).await.is_err(), "the root user has no policy mapping");
    assert!(iam.policy_db_update_builtin(&ctx, true, request("", "nobody", &["read-data"])).await.is_err(), "the group must exist");
    assert!(iam.policy_db_update_builtin(&ctx, true, request("alice", "", &[])).await.is_err());

    let (_, removed, effective) = iam.policy_db_update_builtin(&ctx, false, request("alice", "", &["write-data"])).await.unwrap();
    assert_eq!((removed, effective), (names(&["write-data"]), names(&["read-data"])));

    iam.policy_db_update_builtin(&ctx, true, request("", "devs", &["write-data"])).await.unwrap();
    assert_eq!(iam.get_group_description("devs").await.unwrap().policy, "write-data");
    assert_eq!(iam.policy_db_get("alice", &[]).await.unwrap(), names(&["read-data", "write-data"]), "alice is a member of the group");
    assert_eq!(iam.policy_db_get("alice", &names(&["devs"])).await.unwrap(), names(&["read-data", "write-data"]), "a group that is named and that the user belongs to is counted once");
    let mut with_group = put_object("alice", "data", "x");
    with_group.groups = names(&["devs"]);
    assert!(iam.is_allowed(with_group).await, "the group grants the write");
    assert!(iam.is_allowed(put_object("alice", "data", "x")).await, "a member gets the policies of its groups without naming them");

    iam.set_group_status(&ctx, "devs", false).await.unwrap();
    assert!(text(iam.policy_db_update_builtin(&ctx, true, request("", "devs", &["read-data"])).await).contains("disabled"));
    iam.set_group_status(&ctx, "devs", true).await.unwrap();
    iam.policy_db_update_builtin(&ctx, false, request("", "devs", &["write-data"])).await.unwrap();
    iam.policy_db_update_builtin(&ctx, false, request("alice", "", &["read-data"])).await.unwrap();
    assert!(iam.policy_db_get("alice", &[]).await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_policy_in_use_stays_and_a_built_in_policy_cannot_be_deleted() {
    let server = server_with_policies("policies-delete").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.policy_db_set(&ctx, user_key("alice"), "read-data").await.unwrap();
    iam.add_users_to_group(&ctx, "devs", names(&["alice"])).await.unwrap();
    iam.policy_db_set(&ctx, group_key("devs"), "write-data").await.unwrap();

    assert!(text(iam.delete_policy(&ctx, "read-data", true).await).contains("in use"), "mapped to a user");
    assert!(text(iam.delete_policy(&ctx, "write-data", true).await).contains("in use"), "mapped to a group");
    assert!(text(iam.delete_policy(&ctx, "readonly", true).await).contains("not allowed to be deleted"));
    assert!(iam.delete_policy(&ctx, "", true).await.is_err());
    iam.delete_policy(&ctx, "never-existed", true).await.unwrap();

    iam.policy_db_set(&ctx, user_key("alice"), "").await.unwrap();
    iam.delete_policy(&ctx, "read-data", true).await.unwrap();
    assert!(iam.info_policy("read-data").is_err());
    iam.delete_policy(&ctx, "deny-secret", true).await.unwrap();
    iam.load_policy(&ctx, "deny-secret").await.unwrap();
    iam.load_policy(&ctx, "write-data").await.unwrap();
    assert!(iam.load_policy(&ctx, "").await.is_err());
    // a peer deleted the policy from the store: its notification drops the policy from the cache and from the mappings that name it
    iam.policy_db_set(&ctx, user_key("alice"), "write-data").await.unwrap();
    iam.store().iam_storage_api.delete_iam_config(&ctx, "config/iam/policies/write-data/policy.json").await.unwrap();
    assert!(iam.info_policy("write-data").is_ok(), "the cache has not heard of it yet");
    iam.delete_policy(&ctx, "write-data", false).await.unwrap();
    assert!(iam.info_policy("write-data").is_err());
    assert!(iam.policy_db_get("alice", &[]).await.unwrap().is_empty());
    assert!(!iam.is_allowed(put_object("alice", "data", "x")).await);
}
