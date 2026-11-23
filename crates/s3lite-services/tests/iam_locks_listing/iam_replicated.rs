//! Changes that arrive from another site carry the time they were made. A change older than what is stored here is
//! refused (or only advances a revocation boundary), a newer one wins, and a deletion is remembered so that an older
//! creation cannot bring the record back.
use crate::common::{READ_DATA_POLICY, WRITE_DATA_POLICY, ctx, policy_of, text, user_request};
use crate::server::TestServer;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::PolicyAssociationReq;
use s3lite_ports::cmd::iam_cache::IamReplicationAt;
use s3lite_ports::hubs::iam::{
    CredentialLookup, GroupAdministration, PolicyAdministration, PolicyAssignment,
    ServiceAccountAdministration, UserAdministration,
};
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_service_core::cmd::iam;
use s3lite_service_core::cmd::hub_ports::{IamAccountPeerBroadcast, IamPeerBroadcast};
use s3lite_types::reloc::iam::{NewServiceAccountOpts, REG_USER, snapshot};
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
use s3lite_time::Timestamp;
use std::time::Duration;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

/// The context of a change another site made `seconds` from now (negative: before).
fn replicated_at(seconds: i64) -> Ctx {
    let at = if seconds >= 0 { Timestamp::now() + Duration::from_secs(seconds as u64) } else { Timestamp::now() - Duration::from_secs((-seconds) as u64) };
    ctx().with_value(IamReplicationAt(at))
}

fn user_key(name: &str) -> MappedPolicyKey<'_> {
    MappedPolicyKey { name, user_type: REG_USER, is_group: false }
}

fn group_key(name: &str) -> MappedPolicyKey<'_> {
    MappedPolicyKey { name, user_type: REG_USER, is_group: true }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_user_deleted_by_another_site_stays_deleted_against_older_events() {
    let server = TestServer::start("replicated-user").await;
    let iam = server.iam();
    iam.create_user(&ctx(), "alice", user_request("alice-secret-key")).await.unwrap();

    iam.delete_user(&replicated_at(5), "alice", false).await.unwrap();
    assert!(!iam.get_user(&ctx(), "alice").await.1, "the newer deletion wins");
    iam.delete_user(&replicated_at(5), "alice", false).await.unwrap();
    assert!(text(iam.delete_user(&replicated_at(1), "alice", false).await).contains("predates a stored revision"), "an older deletion of a deleted user");
    iam.add_users_to_group(&replicated_at(-30), "devs", Vec::new()).await.unwrap();
    iam.create_user(&ctx(), "alice", user_request("alice-secret-key")).await.unwrap();
    assert!(iam.get_user(&ctx(), "alice").await.1, "a deliberate local recreation is allowed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_older_deletion_only_advances_the_revocation_boundary_of_a_user_that_was_changed_since() {
    let server = TestServer::start("replicated-boundary").await;
    let iam = server.iam();
    let ctx_local = ctx();
    iam.create_user(&ctx_local, "alice", user_request("alice-secret-key")).await.unwrap();
    let (child, _) = iam.new_service_account(&ctx_local, "alice", Vec::new(), NewServiceAccountOpts::default()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;
    iam.set_user_status(&ctx_local, "alice", s3lite_services::admin_types::ACCOUNT_ENABLED).await.unwrap();

    // a deletion another site made before the last local change: the user stays, and what was issued before it goes
    iam.delete_user(&replicated_at(-1), "alice", false).await.unwrap();
    assert!(iam.get_user(&ctx_local, "alice").await.1, "the user was changed after that deletion");
    assert!(!iam.get_user(&ctx_local, &child.access_key).await.1, "the service account was issued before the revocation boundary");
    // the same event again, and an older one, change nothing
    assert!(text(iam.delete_user(&replicated_at(-60), "alice", false).await).contains("predates a stored revision"), "older than the boundary already kept");
    assert!(iam.get_user(&ctx_local, "alice").await.1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_group_change_older_than_the_stored_group_is_refused_and_a_newer_one_applies() {
    let server = TestServer::start("replicated-group").await;
    let iam = server.iam();
    iam.create_user(&ctx(), "alice", user_request("alice-secret-key")).await.unwrap();
    iam.create_user(&ctx(), "bob", user_request("bob-secret-key")).await.unwrap();
    iam.add_users_to_group(&ctx(), "devs", names(&["alice"])).await.unwrap();

    assert!(text(iam.add_users_to_group(&replicated_at(-60), "devs", names(&["bob"])).await).contains("predates a stored revision"));
    iam.add_users_to_group(&replicated_at(10), "devs", names(&["bob"])).await.unwrap();
    assert_eq!(iam.get_group_description("devs").await.unwrap().members, names(&["alice", "bob"]));
    let (_, removal) = iam.remove_users_from_group(&replicated_at(20), "devs", names(&["alice"])).await;
    removal.unwrap();
    assert_eq!(iam.get_group_description("devs").await.unwrap().members, names(&["bob"]));
    let (_, removal) = iam.remove_users_from_group(&replicated_at(-60), "devs", names(&["bob"])).await;
    assert!(text(removal).contains("predates a stored revision"));

    // an empty replicated removal deletes the group, whatever it holds
    let (_, removal) = iam.remove_users_from_group(&replicated_at(30), "devs", Vec::new()).await;
    removal.unwrap();
    assert!(iam.list_groups(&ctx()).await.unwrap().is_empty());
    assert!(text(iam.add_users_to_group(&replicated_at(25), "devs", names(&["alice"])).await).contains("predates a stored revision"), "the group was deleted after that event");
    let (_, removal) = iam.remove_users_from_group(&replicated_at(40), "never-existed", Vec::new()).await;
    removal.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn policies_and_their_mappings_follow_the_order_of_the_events_that_made_them() {
    let server = TestServer::start("replicated-policy").await;
    let iam = server.iam();
    iam.create_user(&ctx(), "alice", user_request("alice-secret-key")).await.unwrap();
    iam.set_policy(&ctx(), "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    iam.set_policy(&ctx(), "write-data", policy_of(WRITE_DATA_POLICY)).await.unwrap();

    iam.policy_db_set(&replicated_at(5), user_key("alice"), "read-data").await.unwrap();
    assert!(text(iam.policy_db_set(&replicated_at(-60), user_key("alice"), "write-data").await).contains("predates a stored revision"));
    iam.policy_db_set(&replicated_at(10), user_key("alice"), "").await.unwrap();
    assert!(text(iam.policy_db_set(&replicated_at(7), user_key("alice"), "read-data").await).contains("predates a stored revision"), "the mapping was removed after that event");
    iam.policy_db_set(&replicated_at(20), user_key("alice"), "write-data").await.unwrap();
    assert_eq!(iam.policy_db_get("alice", &[]).await.unwrap(), names(&["write-data"]));

    // a mapping is refused below a parent that revoked later
    iam.delete_user(&replicated_at(40), "alice", false).await.unwrap();
    assert!(iam.policy_db_set(&replicated_at(30), user_key("alice"), "read-data").await.is_err());
    assert!(iam.policy_db_set(&replicated_at(50), user_key("alice"), "read-data").await.is_err(), "a mapping below a deleted parent is refused");

    iam.delete_policy(&replicated_at(60), "write-data", true).await.unwrap();
    assert!(iam.info_policy("write-data").is_err());
    assert!(text(iam.delete_policy(&replicated_at(55), "write-data", true).await).contains("predates a stored revision"));
    iam.delete_policy(&replicated_at(70), "never-existed", true).await.unwrap();
    let (_, replicated) = s3lite_services::cmd::iam_replication_time(&replicated_at(1));
    assert!(replicated);
    let request = PolicyAssociationReq { group: "nobody".into(), policies: names(&["read-data"]), ..Default::default() };
    assert!(iam.policy_db_update_builtin(&ctx(), true, request).await.is_err());
    iam.policy_db_set(&replicated_at(80), group_key("devs"), "read-data").await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_snapshot_of_another_site_is_applied_once() {
    let server = TestServer::start("replicated-svc").await;
    let iam = server.iam();
    iam.create_user(&ctx(), "alice", user_request("alice-secret-key")).await.unwrap();
    let snapshot = || NewServiceAccountOpts { access_key: "svcacct1".into(), secret_key: "svcacct1-secret".into(), name: "from-site-b".into(), ..Default::default() };

    let at = Timestamp::now() + Duration::from_secs(5);
    let replicated = ctx().with_value(IamReplicationAt(at));
    iam.new_service_account(&replicated, "alice", Vec::new(), snapshot()).await.unwrap();
    iam.new_service_account(&replicated, "alice", Vec::new(), snapshot()).await.unwrap();
    assert_eq!(iam.list_service_accounts(&ctx(), "alice").await.unwrap().len(), 1, "the duplicate was an acknowledgement");
    assert!(text(iam.new_service_account(&ctx(), "alice", Vec::new(), snapshot()).await).contains("already taken"), "a local create does not replace a live account");
    assert!(text(iam.new_service_account(&replicated_at(-60), "alice", Vec::new(), snapshot()).await).contains("predates a stored revision"));

    iam.delete_service_account(&replicated_at(10), "svcacct1", false).await.unwrap();
    assert!(iam.list_service_accounts(&ctx(), "alice").await.unwrap().is_empty());
    iam.delete_service_account(&replicated_at(10), "svcacct1", false).await.unwrap();
    iam.delete_service_account(&replicated_at(12), "never-existed", false).await.unwrap();
    assert!(text(iam.new_service_account(&replicated_at(8), "alice", Vec::new(), snapshot()).await).contains("predates a stored revision"), "an older snapshot cannot bring the account back");
}
