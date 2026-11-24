//! The edges of the IAM revision protocol: what a peer's reply says of a call, the answer of a node whose IAM is not up, the
//! items a peer sends that cannot be applied, and the items this site cannot complete from its records.
use crate::common::{ctx, text, user_request};
use crate::iam_damage::store_record;
use crate::server::TestServer;
use s3lite_services::admin_types;
use s3lite_services::admin_types::{GroupAddRemove, SRGroupInfo, SRIAMItem, SRIAMUser};
use s3lite_services::cmd::*;
use s3lite_sitepb::pb;
use s3lite_time::Timestamp;
use std::time::Duration;

fn later(seconds: u64) -> Timestamp {
    Timestamp::now() + Duration::from_secs(seconds)
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

fn item_of(sriam_item: SRIAMItem) -> IamReplicationItem {
    IamReplicationItem { sriam_item, ..Default::default() }
}

fn reply(version: i64, node: &str, instance: &str, digest: &str, errors: &[&str]) -> pb::IamRevisionsReply {
    pb::IamRevisionsReply { version, node: node.into(), instance: instance.into(), digest: digest.into(), errors: names(errors) }
}

#[test]
fn a_reply_is_acknowledged_only_when_the_peer_speaks_the_protocol_and_names_itself() {
    let (status, outcome) = acknowledged_revision_reply(reply(IAM_REVISION_PROTOCOL, "n1", "i1", "d1", &[]));
    assert!(outcome.is_ok());
    assert_eq!((status.node.as_str(), status.instance.as_str(), status.digest.as_str()), ("n1", "i1", "d1"));
    for bad in [reply(IAM_REVISION_PROTOCOL + 1, "n", "i", "d", &[]), reply(IAM_REVISION_PROTOCOL, "", "i", "d", &[]), reply(IAM_REVISION_PROTOCOL, "n", "", "d", &[]), reply(IAM_REVISION_PROTOCOL, "n", "i", "", &[])] {
        assert!(text(acknowledged_revision_reply(bad).1).contains("did not acknowledge"));
    }
    let (_, failed) = acknowledged_revision_reply(reply(IAM_REVISION_PROTOCOL, "n", "i", "d", &["item 0 (policy): no", "item 2 (user): no"]));
    assert_eq!(text(failed), "IAM revision batch: item 0 (policy): no; item 2 (user): no");
    assert_eq!(IamRevisionBatchError::default().error(), "IAM revision batch: ");
}

#[test]
fn the_acknowledgements_of_a_peer_are_dropped_when_a_node_of_it_starts_a_new_incarnation() {
    let status = |node: &str, instance: &str| IamRevisionStatus { version: IAM_REVISION_PROTOCOL, node: node.into(), instance: instance.into(), digest: "d".into() };
    let mut progress = IamRevisionProgress::default();
    progress.observe_peer(&status("n1", "a"));
    progress.acknowledged.insert("x".into(), "y".into());
    progress.observe_peer(&status("n1", "a"));
    assert_eq!(progress.acknowledged.len(), 1, "the same incarnation keeps them");
    progress.observe_peer(&status("n2", "b"));
    assert!(progress.acknowledged.is_empty(), "a node seen for the first time drops them");
    progress.acknowledged.insert("x".into(), "y".into());
    progress.observe_peer(&status("n1", "c"));
    assert!(progress.acknowledged.is_empty(), "a node that came back as a new incarnation too");
    assert_eq!(progress.instances["n1"], "c");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_whose_iam_is_not_up_cannot_tell_the_status_of_its_revisions() {
    let bare: &'static AppState = Box::leak(Box::new(AppState::new()));
    *bare.iam.iam_sys.write() = Some(new_iam_handle(AuthCtx::of(bare)));
    assert!(text(peer_iam_revisions(bare, &ctx(), &[]).await).contains("IAM is not initialized"));
}

async fn server_with_alice(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    server.iam().create_user(&ctx(), "alice", user_request("alice-secret-key")).await.unwrap();
    server.iam().add_users_to_group(&ctx(), "devs", names(&["alice"])).await.unwrap();
    server
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_item_with_a_boundary_a_stale_revocation_or_a_record_that_cannot_be_read_is_applied_as_far_as_it_can_be() {
    let server = server_with_alice("edges-apply").await;
    let ctx = ctx();
    let auth = AuthCtx::of(server.app);
    let at = later(30);

    // a boundary that is not after the item: the item is applied under it (an unknown type then fails on its own)
    let mut bounded = item_of(SRIAMItem { type_: "unknown".into(), updated_at: at.clone(), ..Default::default() });
    bounded.revoked_before = later(10);
    assert!(apply_iam_replication_item(&auth, &ctx, bounded).await.is_err());

    // a revocation older than the stored one is no failure: the peer holds the newer state already
    let revoke = |name: &str, updated_at: Timestamp| item_of(SRIAMItem { type_: IAM_STS_DELETE_TYPE.into(), name: name.into(), updated_at, ..Default::default() });
    apply_iam_replication_item(&auth, &ctx, revoke("token-1", at.clone())).await.unwrap();
    apply_iam_replication_item(&auth, &ctx, revoke("token-1", later(5))).await.unwrap();
    store_record(&server, "config/iam/sts/token-bad/identity.json", b"{not json").await;
    assert!(apply_iam_replication_item(&auth, &ctx, revoke("token-bad", at.clone())).await.is_err(), "a token record that cannot be read");

    // the boundaries of a user or a group whose record cannot be read fail with the reason; a group boundary needs its time
    store_record(&server, "config/iam/users/zed/identity.json", b"{not json").await;
    let mut user = item_of(SRIAMItem { type_: IAM_USER_BOUNDARY_TYPE.into(), updated_at: at.clone(), ..Default::default() });
    user.user_revocation = Some(IamUserBoundary { user: "zed".into(), before: at.clone() });
    assert!(apply_iam_replication_item(&auth, &ctx, user).await.is_err());
    store_record(&server, "config/iam/groups/broken/members.json", b"{not json").await;
    let mut group = item_of(SRIAMItem { type_: IAM_GROUP_BOUNDARY_TYPE.into(), updated_at: at.clone(), ..Default::default() });
    group.group_revocation = Some(IamGroupBoundary { group: "broken".into(), before: at.clone() });
    assert!(apply_iam_replication_item(&auth, &ctx, group.clone()).await.is_err());
    group.group_revocation = Some(IamGroupBoundary { group: String::new(), before: at.clone() });
    assert!(apply_iam_replication_item(&auth, &ctx, group.clone()).await.is_err(), "a boundary of no group");
    group.group_revocation = Some(IamGroupBoundary { group: "devs".into(), before: zero_time() });
    assert!(apply_iam_replication_item(&auth, &ctx, group).await.is_err(), "a boundary of no time");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_item_is_not_completed_from_records_that_cannot_be_read() {
    let server = server_with_alice("edges-complete").await;
    let ctx = ctx();
    let site = &server.app.repl.site_replication_sys;
    let sender = |type_: &str, patch: &dyn Fn(&mut SRIAMItem)| {
        let mut item = SRIAMItem { type_: type_.to_string(), updated_at: later(0), ..Default::default() };
        patch(&mut item);
        item
    };

    store_record(&server, "config/iam/sts/token-bad/identity.json", b"{not json").await;
    let revoke = sender(IAM_STS_DELETE_TYPE, &|item| item.name = "token-bad".into());
    assert!(site.replication_item(&ctx, revoke).await.1.is_err(), "a token whose record cannot be read");

    store_record(&server, "config/iam/service-accounts/svcbad/identity.json", b"{not json").await;
    let create = |key: &str| sender(admin_types::SRIAM_ITEM_SVC_ACC, &|item| item.svc_acc_change = Some(admin_types::SRSvcAccChange { create: Some(admin_types::SRSvcAccCreate { access_key: key.into(), ..Default::default() }), ..Default::default() }));
    assert!(site.replication_item(&ctx, create("svcbad")).await.1.is_err(), "a service account whose record cannot be read");

    store_record(&server, "config/iam/groups/broken/members.json", b"{not json").await;
    let group = |name: &str, remove: bool| sender(admin_types::SRIAM_ITEM_GROUP_INFO, &|item| item.group_info = Some(SRGroupInfo { update_req: GroupAddRemove { group: name.into(), is_remove: remove, ..Default::default() } }));
    assert!(site.replication_item(&ctx, group("broken", false)).await.1.is_err(), "a group snapshot of a record that cannot be read");
    assert!(site.replication_item(&ctx, group("broken", true)).await.1.is_err(), "a group boundary of a record that cannot be read");

    store_record(&server, "config/iam/users/zed/identity.json", b"{not json").await;
    let user = sender(admin_types::SRIAM_ITEM_IAM_USER, &|item| item.iam_user = Some(SRIAMUser { access_key: "zed".into(), is_delete_req: false, ..Default::default() }));
    assert!(site.replication_item(&ctx, user).await.1.is_err(), "a user whose record cannot be read");

    // a group item of another type is no group snapshot nor boundary
    let other = sender(admin_types::SRIAM_ITEM_POLICY, &|item| item.group_info = Some(SRGroupInfo { update_req: GroupAddRemove { group: "devs".into(), is_remove: true, ..Default::default() } }));
    let (sent, outcome) = site.replication_item(&ctx, other).await;
    outcome.unwrap();
    assert!(!sent.group_snapshot && sent.group_revocation.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_group_and_a_user_that_were_revoked_before_are_sent_as_their_boundary() {
    let server = server_with_alice("edges-boundary").await;
    let ctx = ctx();
    let site = &server.app.repl.site_replication_sys;
    let store = server.iam().store();
    let boundary = later(0);

    let mut group = GroupInfo::default();
    store.iam_storage_api.load_iam_config(&ctx, &mut group, &get_group_info_path("devs")).await.unwrap();
    group.revoked_before = boundary.clone();
    store.iam_storage_api.save_iam_config(&ctx, &group, &get_group_info_path("devs"), Vec::new()).await.unwrap();
    let removal = SRIAMItem { type_: admin_types::SRIAM_ITEM_GROUP_INFO.into(), updated_at: later(0), group_info: Some(SRGroupInfo { update_req: GroupAddRemove { group: "devs".into(), is_remove: true, ..Default::default() } }), ..Default::default() };
    let (sent, outcome) = site.replication_item(&ctx, removal).await;
    outcome.unwrap();
    assert_eq!(sent.type_, IAM_GROUP_BOUNDARY_TYPE);
    assert_eq!(sent.group_revocation.unwrap().group, "devs");

    let mut identity = UserIdentity::default();
    let path = get_user_identity_path("alice", REG_USER);
    store.iam_storage_api.load_iam_config(&ctx, &mut identity, &path).await.unwrap();
    identity.revoked_before = boundary;
    store.iam_storage_api.save_iam_config(&ctx, &identity, &path, Vec::new()).await.unwrap();
    let deletion = SRIAMItem { type_: admin_types::SRIAM_ITEM_IAM_USER.into(), updated_at: later(0), iam_user: Some(SRIAMUser { access_key: "alice".into(), is_delete_req: true, ..Default::default() }), ..Default::default() };
    let (sent, outcome) = site.replication_item(&ctx, deletion).await;
    outcome.unwrap();
    assert_eq!(sent.type_, IAM_USER_BOUNDARY_TYPE);
    assert_eq!(sent.user_revocation.unwrap().user, "alice");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn items_of_deleted_groups_users_and_accounts_are_not_sent_and_the_items_of_a_peer_for_accounts_are_handed_on() {
    let server = server_with_alice("edges-deleted").await;
    let iam = server.iam();
    let ctx = ctx();
    let site = &server.app.repl.site_replication_sys;
    let auth = AuthCtx::of(server.app);
    let sender = |type_: &str, patch: &dyn Fn(&mut SRIAMItem)| {
        let mut item = SRIAMItem { type_: type_.to_string(), updated_at: later(0), ..Default::default() };
        patch(&mut item);
        item
    };
    let group = |name: &str, remove: bool| sender(admin_types::SRIAM_ITEM_GROUP_INFO, &|item| item.group_info = Some(SRGroupInfo { update_req: GroupAddRemove { group: name.into(), is_remove: remove, ..Default::default() } }));
    let user = |delete: bool| sender(admin_types::SRIAM_ITEM_IAM_USER, &|item| item.iam_user = Some(SRIAMUser { access_key: "bob".into(), is_delete_req: delete, ..Default::default() }));

    // a group that was deleted is not sent as a snapshot; its deletion is sent as it is
    iam.add_users_to_group(&ctx, "gone", names(&["alice"])).await.unwrap();
    iam.remove_users_from_group(&ctx, "gone", names(&["alice"])).await.1.unwrap();
    iam.remove_users_from_group(&ctx, "gone", Vec::new()).await.1.unwrap();
    assert!(site.replication_item(&ctx, group("gone", false)).await.1.is_err());
    assert_eq!(site.replication_item(&ctx, group("gone", true)).await.0.type_, admin_types::SRIAM_ITEM_GROUP_INFO);
    // the same for a user
    iam.create_user(&ctx, "bob", user_request("bob-secret-key")).await.unwrap();
    iam.delete_user(&ctx, "bob", false).await.unwrap();
    assert!(site.replication_item(&ctx, user(false)).await.1.is_err());
    assert_eq!(site.replication_item(&ctx, user(true)).await.0.type_, admin_types::SRIAM_ITEM_IAM_USER);

    // a service account that expired in the storage is not sent either
    let expired = br#"{"version":1,"credentials":{"accessKey":"oldsvc","secretKey":"oldsvc-secret-key","expiration":"2020-01-01T00:00:00Z","status":"on"},"updatedAt":"2020-01-01T00:00:00Z"}"#;
    store_record(&server, "config/iam/service-accounts/oldsvc/identity.json", expired).await;
    let create = sender(admin_types::SRIAM_ITEM_SVC_ACC, &|item| item.svc_acc_change = Some(admin_types::SRSvcAccChange { create: Some(admin_types::SRSvcAccCreate { access_key: "oldsvc".into(), ..Default::default() }), ..Default::default() }));
    assert!(site.replication_item(&ctx, create).await.1.is_err());

    // a group snapshot of a peer is applied under its flag; the account items of a peer go to the handlers of the site
    let mut snapshot = item_of(group("snap", false));
    snapshot.group_snapshot = true;
    let _ = apply_iam_replication_item(&auth, &ctx, snapshot).await;
    for type_ in [admin_types::SRIAM_ITEM_SVC_ACC, admin_types::SRIAM_ITEM_STS_ACC] {
        assert!(apply_iam_replication_item(&auth, &ctx, item_of(sender(type_, &|_| {}))).await.is_err(), "{type_} without its change");
    }
}
