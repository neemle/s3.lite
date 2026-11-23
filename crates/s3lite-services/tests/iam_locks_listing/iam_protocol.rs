//! The IAM revision protocol between sites: which deletions a site remembers and how they are described to a peer, how
//! the items of a peer are applied here, and what the status of a site says.
use crate::common::{READ_DATA_POLICY, ctx, policy_of, text, user_request};
use crate::server::TestServer;
use s3lite_services::admin_types::{self, GroupAddRemove, SRGroupInfo, SRIAMItem, SRIAMUser, SRPolicyMapping};
use s3lite_iam::{
    AuthPorts, IAM_GROUP_BOUNDARY_TYPE, IAM_STS_DELETE_TYPE, IAM_USER_BOUNDARY_TYPE,
    deletion_replication_items, iam_deletion_item, iam_deletion_path, iam_replication_marker,
};
use s3lite_iam::iam_replication_protocol::apply_iam_replication_item;
use s3lite_ports::hubs::iam::{
    CredentialLookup, GroupAdministration, PolicyAdministration, PolicyAssignment,
    ServiceAccountAdministration, UserAdministration,
};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::{AuthCtx, BucketConfigUpdates, auth, iam, peer_iam_revisions, policy};
use s3lite_service_core::cmd::hub_ports::{
    IamAccountPeerBroadcast, RemoteTargetAdministration, ReplicationStatsUpdates,
    SitePeerCredentialHandlers,
};
use s3lite_service_core::cmd::iam_types::{
    IAM_REVISION_PROTOCOL, IamGroupBoundary, IamReplicationItem, IamRevisionBatch, IamUserBoundary,
    MAX_IAM_REVISION_BATCH,
};
use s3lite_service_core::cmd::request_auth_types::account;
use s3lite_service_core::cmd::site_replication_types::SITE_REPLICATOR_SVC_ACC;
use s3lite_types::reloc::iam::{
    IamRevision, NewServiceAccountOpts, REG_USER, STS_USER, SVC_USER, get_group_info_path,
    get_mapped_policy_path, get_policy_doc_path, get_user_identity_path, snapshot,
};
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::logger::target::loggertypes as types;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::time::Duration;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

fn later(seconds: u64) -> Timestamp {
    Timestamp::now() + Duration::from_secs(seconds)
}

fn deleted(updated_at: Timestamp) -> IamRevision {
    IamRevision { deleted: true, updated_at, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_deleted_user_token_and_service_account_is_described_to_a_peer_by_what_it_was() {
    let server = TestServer::start("protocol-describe").await;
    let iam = &server.app.iam;
    let at = later(0);

    let (item, described) = iam_deletion_item(iam, &get_user_identity_path("alice", REG_USER), deleted(at.clone()));
    assert!(described);
    assert_eq!(item.type_, admin_types::SRIAM_ITEM_IAM_USER);
    let user = item.iam_user.as_ref().unwrap();
    assert!(user.is_delete_req && user.access_key == "alice");
    assert_eq!(item.updated_at, at);

    let (item, described) = iam_deletion_item(iam, &get_user_identity_path("token", STS_USER), deleted(at.clone()));
    assert!(described && item.type_ == IAM_STS_DELETE_TYPE && item.name == "token");
    let expired = IamRevision { expires_at: Timestamp::now() - Duration::from_secs(60), ..deleted(at.clone()) };
    assert!(!iam_deletion_item(iam, &get_user_identity_path("token", STS_USER), expired).1, "an expired token needs no deletion to be replayed");

    let (item, described) = iam_deletion_item(iam, &get_user_identity_path("svcacct1", SVC_USER), deleted(at.clone()));
    assert!(described && item.type_ == admin_types::SRIAM_ITEM_SVC_ACC);
    assert_eq!(item.svc_acc_change.unwrap().delete.unwrap().access_key, "svcacct1");
    assert!(!iam_deletion_item(iam, &get_user_identity_path(SITE_REPLICATOR_SVC_ACC, SVC_USER), deleted(at.clone())).1, "the replicator account is never replayed");
    let of_root = IamRevision { credentials: s3lite_services::internal::auth::Credentials { parent_user: iam.active_cred.read().access_key.clone(), ..Default::default() }, ..deleted(at.clone()) };
    assert!(!iam_deletion_item(iam, &get_user_identity_path("rootchild", SVC_USER), of_root).1, "the accounts of the root user are local");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_deleted_group_policy_and_mapping_is_described_to_a_peer_by_what_it_was() {
    let server = TestServer::start("protocol-describe-more").await;
    let iam = &server.app.iam;
    let at = later(0);

    let (item, described) = iam_deletion_item(iam, &get_group_info_path("devs"), deleted(at.clone()));
    assert!(described && item.group_info.unwrap().update_req.is_remove);
    let (item, described) = iam_deletion_item(iam, &get_policy_doc_path("read-data"), deleted(at.clone()));
    assert!(described && item.type_ == admin_types::SRIAM_ITEM_POLICY && item.name == "read-data");

    for (path, group, user_type) in [
        (get_mapped_policy_path("alice", REG_USER, false), false, REG_USER),
        (get_mapped_policy_path("devs", REG_USER, true), true, REG_USER),
        (get_mapped_policy_path("cn=virtual", STS_USER, false), false, STS_USER),
        (get_mapped_policy_path("svcacct1", SVC_USER, false), false, SVC_USER),
    ] {
        let (item, described) = iam_deletion_item(iam, &path, deleted(at.clone()));
        let mapping = item.policy_mapping.unwrap();
        assert!(described && mapping.is_group == group && mapping.user_type == user_type as i32, "{path}");
    }
    assert!(!iam_deletion_item(iam, "config/iam/policydb/orphan", deleted(at.clone())).1, "a mapping path without a name");
    assert!(!iam_deletion_item(iam, "config/iam/format.json", deleted(at.clone())).1, "other config is not a deletion");
    assert!(!iam_deletion_item(iam, &get_user_identity_path("alice", REG_USER), IamRevision::default()).1, "a live record is no deletion");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_live_parent_with_an_older_revocation_still_replays_its_boundary() {
    let server = TestServer::start("protocol-boundary").await;
    let iam = &server.app.iam;
    let live = IamRevision { revoked_before: later(0), ..Default::default() };
    let (item, described) = iam_deletion_item(iam, &get_user_identity_path("alice", REG_USER), live.clone());
    assert!(described && item.type_ == admin_types::SRIAM_ITEM_IAM_USER);
    let (item, described) = iam_deletion_item(iam, &get_group_info_path("devs"), live.clone());
    assert!(described && item.type_ == admin_types::SRIAM_ITEM_GROUP_INFO);

    let snapshot = HashMap::from([
        (get_user_identity_path("alice", REG_USER), live.clone()),
        (get_group_info_path("devs"), live),
        (get_user_identity_path("token", STS_USER), IamRevision { expires_at: later(3600), ..deleted(later(0)) }),
        (get_policy_doc_path("old"), deleted(later(0))),
        (get_user_identity_path("bob", REG_USER), deleted(later(0))),
        ("config/iam/format.json".to_string(), deleted(later(0))),
    ]);
    let items = deletion_replication_items(iam, &snapshot);
    let types: Vec<&str> = items.iter().map(|item| item.type_.as_str()).collect();
    assert_eq!(types, [IAM_USER_BOUNDARY_TYPE, admin_types::SRIAM_ITEM_IAM_USER, IAM_STS_DELETE_TYPE, IAM_GROUP_BOUNDARY_TYPE, admin_types::SRIAM_ITEM_POLICY], "replay order: users, then tokens, groups, policies");
    assert!(items[0].user_revocation.is_some() && items[0].iam_user.is_none());
    assert!(items[2].sts_expires_at.is_after(&Timestamp::now()));
    assert!(items[3].group_revocation.is_some());
    let marker = iam_replication_marker(&items[0]);
    assert_eq!(marker.0, get_user_identity_path("alice", REG_USER));
    assert!(marker.1.starts_with(&format!("{IAM_USER_BOUNDARY_TYPE}:")));
    assert_eq!(iam_replication_marker(&items[3]).0, get_group_info_path("devs"));
    assert_eq!(iam_replication_marker(&items[2]).0, get_user_identity_path("token", STS_USER));
}

/// The path the item deletes (named "n" unless the patch says otherwise) once the patch is applied to an item of the type.
fn deletion_path(type_: &str, patch: &dyn Fn(&mut SRIAMItem)) -> String {
    let mut item = SRIAMItem { type_: type_.to_string(), name: "n".to_string(), ..Default::default() };
    patch(&mut item);
    iam_deletion_path(&item)
}

#[test]
fn a_deletion_item_names_the_path_it_deletes() {
    let item = deletion_path;
    assert_eq!(item(IAM_STS_DELETE_TYPE, &|_| {}), get_user_identity_path("n", STS_USER));
    assert_eq!(item(admin_types::SRIAM_ITEM_IAM_USER, &|item| item.iam_user = Some(SRIAMUser { access_key: "alice".into(), is_delete_req: true, ..Default::default() })), get_user_identity_path("alice", REG_USER));
    assert_eq!(item(admin_types::SRIAM_ITEM_IAM_USER, &|item| item.iam_user = Some(SRIAMUser { access_key: "alice".into(), ..Default::default() })), "", "a user that is not deleted");
    assert_eq!(item(admin_types::SRIAM_ITEM_SVC_ACC, &|item| item.svc_acc_change = Some(admin_types::SRSvcAccChange { delete: Some(admin_types::SRSvcAccDelete { access_key: "svc".into(), ..Default::default() }), ..Default::default() })), get_user_identity_path("svc", SVC_USER));
    assert_eq!(item(admin_types::SRIAM_ITEM_SVC_ACC, &|_| {}), "");
}

#[test]
fn a_deletion_item_of_a_group_policy_or_mapping_names_the_path_it_deletes() {
    let item = deletion_path;
    let removal = |members: &[&str]| SRGroupInfo { update_req: GroupAddRemove { group: "devs".into(), members: names(members), is_remove: true, ..Default::default() } };
    assert_eq!(item(admin_types::SRIAM_ITEM_GROUP_INFO, &|item| item.group_info = Some(removal(&[]))), get_group_info_path("devs"));
    assert_eq!(item(admin_types::SRIAM_ITEM_GROUP_INFO, &|item| item.group_info = Some(removal(&["alice"]))), "", "a removal of members is no deletion of the group");
    assert_eq!(item(admin_types::SRIAM_ITEM_POLICY, &|_| {}), get_policy_doc_path("n"));
    assert_eq!(item(admin_types::SRIAM_ITEM_POLICY, &|item| item.policy = b"{}".to_vec()), "");
    let mapping = |policy: &str| SRPolicyMapping { user_or_group: "alice".into(), user_type: REG_USER as i32, policy: policy.into(), ..Default::default() };
    assert_eq!(item(admin_types::SRIAM_ITEM_POLICY_MAPPING, &|item| item.policy_mapping = Some(mapping(""))), get_mapped_policy_path("alice", REG_USER, false));
    assert_eq!(item(admin_types::SRIAM_ITEM_POLICY_MAPPING, &|item| item.policy_mapping = Some(mapping("read-data"))), "");
    assert_eq!(item("something-else", &|_| {}), "");
}

fn batch(items: Vec<IamReplicationItem>) -> Vec<u8> {
    serde_json::to_vec(&IamRevisionBatch { version: IAM_REVISION_PROTOCOL, items }).unwrap()
}

fn item_of(sriam_item: SRIAMItem) -> IamReplicationItem {
    IamReplicationItem { sriam_item, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_status_of_a_site_names_its_node_instance_and_revisions_and_a_bad_batch_is_refused() {
    let server = TestServer::start("protocol-status").await;
    let ctx = ctx();
    let status = peer_iam_revisions(server.app, &ctx, &[]).await.unwrap();
    assert_eq!(status.version, IAM_REVISION_PROTOCOL);
    assert!(!status.node.is_empty() && !status.instance.is_empty() && !status.digest.is_empty() && status.errors.is_empty());
    *server.app.cells.rt.local_node_name.write() = "node-7".to_string();
    assert_eq!(peer_iam_revisions(server.app, &ctx, &[]).await.unwrap().node, "node-7");

    assert!(peer_iam_revisions(server.app, &ctx, b"{not json").await.is_err());
    assert!(peer_iam_revisions(server.app, &ctx, &serde_json::to_vec(&IamRevisionBatch { version: 99, items: vec![item_of(SRIAMItem::default())] }).unwrap()).await.is_err(), "another protocol version");
    assert!(peer_iam_revisions(server.app, &ctx, &batch(Vec::new())).await.is_err(), "an empty batch");
    assert!(peer_iam_revisions(server.app, &ctx, &batch(vec![item_of(SRIAMItem::default()); MAX_IAM_REVISION_BATCH + 1])).await.is_err(), "too many items");
    let reply = peer_iam_revisions(server.app, &ctx, &batch(vec![item_of(SRIAMItem { type_: "unknown".into(), ..Default::default() })])).await.unwrap();
    assert_eq!(reply.errors.len(), 1, "the failure of an item is reported, not raised: {:?}", reply.errors);
}

/// A server with the user alice in the group devs and the policy read-data.
async fn server_for_peer_items(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    let ctx = ctx();
    server.iam().create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    server.iam().add_users_to_group(&ctx, "devs", names(&["alice"])).await.unwrap();
    server.iam().set_policy(&ctx, "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    server
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_boundaries_and_revocations_of_a_peer_are_applied_to_the_local_iam() {
    let server = server_for_peer_items("protocol-apply").await;
    let iam = server.iam();
    let ctx = ctx();
    let auth = AuthCtx::of(server.app);
    let at = later(30);

    // a user boundary (an older revocation of a user that is live) and a group boundary
    let mut boundary = item_of(SRIAMItem { type_: IAM_USER_BOUNDARY_TYPE.into(), updated_at: at.clone(), ..Default::default() });
    boundary.user_revocation = Some(IamUserBoundary { user: "alice".into(), before: at.clone() });
    apply_iam_replication_item(&auth, &ctx, boundary.clone()).await.unwrap();
    assert!(!iam.get_user(&ctx, "alice").await.1, "the boundary newer than the user deleted it");
    boundary.user_revocation = Some(IamUserBoundary { user: String::new(), before: at.clone() });
    assert!(apply_iam_replication_item(&auth, &ctx, boundary).await.is_err(), "a boundary without a user");

    let mut group_boundary = item_of(SRIAMItem { type_: IAM_GROUP_BOUNDARY_TYPE.into(), updated_at: at.clone(), ..Default::default() });
    group_boundary.group_revocation = Some(IamGroupBoundary { group: "devs".into(), before: at.clone() });
    apply_iam_replication_item(&auth, &ctx, group_boundary.clone()).await.unwrap();
    group_boundary.group_revocation = None;
    assert!(apply_iam_replication_item(&auth, &ctx, group_boundary).await.is_err());

    // a token revocation: the key must be a plain name, the time must be set
    let revoke = |name: &str, updated_at: Timestamp| item_of(SRIAMItem { type_: IAM_STS_DELETE_TYPE.into(), name: name.into(), updated_at, ..Default::default() });
    apply_iam_replication_item(&auth, &ctx, revoke("token-1", at.clone())).await.unwrap();
    apply_iam_replication_item(&auth, &ctx, revoke("token-1", at.clone())).await.unwrap();
    for bad in [revoke("", at.clone()), revoke("a/b", at.clone()), revoke("a\\b", at.clone()), revoke("token-2", Timestamp::default())] {
        assert!(apply_iam_replication_item(&auth, &ctx, bad).await.is_err());
    }

    // a boundary later than the record is refused as inconsistent
    let mut inconsistent = item_of(SRIAMItem { type_: admin_types::SRIAM_ITEM_POLICY.into(), name: "read-data".into(), updated_at: at.clone(), ..Default::default() });
    inconsistent.revoked_before = later(600);
    assert!(apply_iam_replication_item(&auth, &ctx, inconsistent).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_policies_of_a_peer_are_applied_to_the_local_iam() {
    let server = server_for_peer_items("protocol-apply-policies").await;
    let iam = server.iam();
    let ctx = ctx();
    let auth = AuthCtx::of(server.app);
    let at = later(30);

    // policies: a snapshot replaces, an empty one deletes, an unparseable one fails
    let mut policy = item_of(SRIAMItem { type_: admin_types::SRIAM_ITEM_POLICY.into(), name: "from-peer".into(), updated_at: at.clone(), policy: READ_DATA_POLICY.as_bytes().to_vec(), ..Default::default() });
    apply_iam_replication_item(&auth, &ctx, policy.clone()).await.unwrap();
    assert!(iam.info_policy("from-peer").is_ok());
    policy.policy = b"not json".to_vec();
    assert!(apply_iam_replication_item(&auth, &ctx, policy.clone()).await.is_err());
    policy.policy = b"{}".to_vec();
    policy.updated_at = later(40);
    apply_iam_replication_item(&auth, &ctx, policy.clone()).await.unwrap();
    assert!(iam.info_policy("from-peer").is_err(), "a blank snapshot deletes the policy too");
    policy.policy = Vec::new();
    policy.updated_at = later(50);
    apply_iam_replication_item(&auth, &ctx, policy).await.unwrap();
    assert!(iam.info_policy("from-peer").is_err(), "an empty snapshot deletes the policy");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_users_groups_and_mappings_of_a_peer_are_applied_to_the_local_iam() {
    let server = server_for_peer_items("protocol-apply-identities").await;
    let iam = server.iam();
    let ctx = ctx();
    let auth = AuthCtx::of(server.app);

    // a user, a group, a mapping and an unknown type
    let user = item_of(SRIAMItem { type_: admin_types::SRIAM_ITEM_IAM_USER.into(), updated_at: later(60), iam_user: Some(SRIAMUser { access_key: "carol".into(), is_delete_req: false, user_req: Some(user_request("carol-secret-key")) }), ..Default::default() });
    apply_iam_replication_item(&auth, &ctx, user).await.unwrap();
    assert!(iam.get_user(&ctx, "carol").await.1);
    let group = item_of(SRIAMItem { type_: admin_types::SRIAM_ITEM_GROUP_INFO.into(), updated_at: later(60), group_info: Some(SRGroupInfo { update_req: GroupAddRemove { group: "ops".into(), members: names(&["carol"]), ..Default::default() } }), ..Default::default() });
    apply_iam_replication_item(&auth, &ctx, group).await.unwrap();
    assert_eq!(iam.get_group_description("ops").await.unwrap().members, names(&["carol"]));
    let mapping = item_of(SRIAMItem { type_: admin_types::SRIAM_ITEM_POLICY_MAPPING.into(), updated_at: later(60), policy_mapping: Some(SRPolicyMapping { user_or_group: "carol".into(), user_type: REG_USER as i32, policy: "read-data".into(), ..Default::default() }), ..Default::default() });
    apply_iam_replication_item(&auth, &ctx, mapping).await.unwrap();
    assert_eq!(iam.policy_db_get("carol", &[]).await.unwrap(), names(&["read-data"]));
    assert!(apply_iam_replication_item(&auth, &ctx, item_of(SRIAMItem { type_: "unknown".into(), ..Default::default() })).await.is_err());
}

fn sender_item(type_: &str, patch: impl FnOnce(&mut SRIAMItem)) -> SRIAMItem {
    let mut item = SRIAMItem { type_: type_.to_string(), updated_at: later(0), ..Default::default() };
    patch(&mut item);
    item
}

/// A server with the user alice in the group devs.
async fn server_for_sending(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    let ctx = ctx();
    server.iam().create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    server.iam().add_users_to_group(&ctx, "devs", names(&["alice"])).await.unwrap();
    server
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_is_completed_from_the_stored_record_before_it_is_sent_to_a_peer() {
    let server = server_for_sending("protocol-send").await;
    let iam = server.iam();
    let ctx = ctx();
    let site = &server.app.repl.site_replication_sys;
    let (account, _) = iam.new_service_account(&ctx, "alice", Vec::new(), NewServiceAccountOpts { access_key: "svcacct1".into(), secret_key: "svcacct1-secret".into(), ..Default::default() }).await.unwrap();

    // a service account goes out as the account stored now
    let create = sender_item(admin_types::SRIAM_ITEM_SVC_ACC, |item| item.svc_acc_change = Some(admin_types::SRSvcAccChange { create: Some(admin_types::SRSvcAccCreate { access_key: account.access_key.clone(), ..Default::default() }), ..Default::default() }));
    let (sent, outcome) = site.replication_item(&ctx, create.clone()).await;
    outcome.unwrap();
    let snapshot = sent.svc_acc_change.clone().unwrap().create.unwrap();
    assert_eq!((snapshot.access_key.as_str(), snapshot.parent.as_str()), ("svcacct1", "alice"));
    assert!(sent.updated_at.is_after(&Timestamp::default()));
    let update = sender_item(admin_types::SRIAM_ITEM_SVC_ACC, |item| item.svc_acc_change = Some(admin_types::SRSvcAccChange { update: Some(admin_types::SRSvcAccUpdate { access_key: account.access_key.clone(), ..Default::default() }), ..Default::default() }));
    assert!(site.replication_item(&ctx, update).await.1.is_ok(), "an edit goes out as the whole record too");
    let nameless = sender_item(admin_types::SRIAM_ITEM_SVC_ACC, |item| item.svc_acc_change = Some(admin_types::SRSvcAccChange::default()));
    assert!(site.replication_item(&ctx, nameless).await.1.is_ok(), "a change without an access key is sent as it is");
    let gone = sender_item(admin_types::SRIAM_ITEM_SVC_ACC, |item| item.svc_acc_change = Some(admin_types::SRSvcAccChange { create: Some(admin_types::SRSvcAccCreate { access_key: "never-was".into(), ..Default::default() }), ..Default::default() }));
    assert!(text(site.replication_item(&ctx, gone).await.1).contains("predates a stored revision"), "an account that is gone is not sent");
    iam.delete_service_account(&ctx, &account.access_key, true).await.unwrap();
    assert!(site.replication_item(&ctx, create).await.1.is_err(), "nor is a deleted one");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_group_is_completed_from_the_stored_record_before_it_is_sent_to_a_peer() {
    let server = server_for_sending("protocol-send-group").await;
    let ctx = ctx();
    let site = &server.app.repl.site_replication_sys;

    // a group goes out with its members and the times they were granted
    let group = |name: &str, remove: bool, members: &[&str]| sender_item(admin_types::SRIAM_ITEM_GROUP_INFO, |item| item.group_info = Some(SRGroupInfo { update_req: GroupAddRemove { group: name.into(), members: names(members), is_remove: remove, ..Default::default() } }));
    let (sent, outcome) = site.replication_item(&ctx, group("devs", false, &["alice"])).await;
    outcome.unwrap();
    assert!(sent.group_snapshot && sent.group_grants.contains_key("alice"));
    assert_eq!(sent.group_info.clone().unwrap().update_req.members, names(&["alice"]));
    assert!(site.replication_item(&ctx, group("nobody", false, &[])).await.1.is_err(), "a group that is not stored");
    let (kept, outcome) = site.replication_item(&ctx, group("devs", true, &[])).await;
    outcome.unwrap();
    assert_eq!(kept.type_, admin_types::SRIAM_ITEM_GROUP_INFO, "a group with no revocation boundary is sent as it is");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_user_and_a_token_revocation_are_completed_from_the_stored_record_before_they_are_sent_to_a_peer() {
    let server = server_for_sending("protocol-send-user").await;
    let ctx = ctx();
    let site = &server.app.repl.site_replication_sys;

    // a user: a deletion of a user that was revoked before goes out as the boundary
    let user = |access_key: &str, delete: bool, at: Timestamp| sender_item(admin_types::SRIAM_ITEM_IAM_USER, |item| {
        item.updated_at = at;
        item.iam_user = Some(SRIAMUser { access_key: access_key.into(), is_delete_req: delete, ..Default::default() });
    });
    let (sent, outcome) = site.replication_item(&ctx, user("alice", false, later(60))).await;
    outcome.unwrap();
    assert!(sent.revoked_before.is_zero());
    assert!(text(site.replication_item(&ctx, user("alice", false, Timestamp::now() - Duration::from_secs(60))).await.1).contains("predates a stored revision"), "the user changed after the item");
    assert_eq!(site.replication_item(&ctx, user("alice", true, later(0))).await.0.type_, admin_types::SRIAM_ITEM_IAM_USER);

    // a token revocation carries the time the token expires
    let revoke = sender_item(IAM_STS_DELETE_TYPE, |item| item.name = "token-1".into());
    assert!(site.replication_item(&ctx, revoke).await.1.is_ok());
}
