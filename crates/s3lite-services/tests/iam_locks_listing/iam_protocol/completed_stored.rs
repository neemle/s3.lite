use s3lite_services::cmd::*;
use crate::common::{ctx, text, user_request};
use crate::server::TestServer;
use s3lite_services::admin_types;
use s3lite_services::admin_types::{GroupAddRemove, SRGroupInfo, SRIAMUser};
use s3lite_time::Timestamp;
use std::time::Duration;
use crate::iam_protocol::names_peer::{later, names, sender_item};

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

/// Rewrites the record stored for the service account `access_key` as it is, behind the back of the IAM system.
async fn rewrite_service_account(server: &TestServer, access_key: &str, edit: impl FnOnce(&mut UserIdentity)) {
    let store = server.iam().store();
    let path = get_user_identity_path(access_key, SVC_USER);
    let mut identity = UserIdentity::default();
    store.iam_storage_api.load_iam_config(&ctx(), &mut identity, &path).await.expect("the stored account");
    edit(&mut identity);
    store.iam_storage_api.save_iam_config(&ctx(), &identity, &path, Vec::new()).await.expect("the rewritten account");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_that_cannot_be_loaded_is_not_sent_and_the_reason_tells_a_stale_account_from_a_damaged_one() {
    let server = server_for_sending("protocol-send-unloadable").await;
    let iam = server.iam();
    let ctx = ctx();
    let site = &server.app.repl.site_replication_sys;
    iam.create_user(&ctx, "bob", user_request("bob-secret-key")).await.unwrap();
    let create = |key: &str| sender_item(admin_types::SRIAM_ITEM_SVC_ACC, |item| item.svc_acc_change = Some(admin_types::SRSvcAccChange { create: Some(admin_types::SRSvcAccCreate { access_key: key.into(), ..Default::default() }), ..Default::default() }));
    for (parent, key) in [("bob", "svc-orphan"), ("alice", "svc-expired"), ("alice", "svc-damaged")] {
        iam.new_service_account(&ctx, parent, Vec::new(), NewServiceAccountOpts { access_key: key.into(), secret_key: format!("{key}-secret"), ..Default::default() }).await.unwrap();
    }

    // the parent was revoked meanwhile: the record is fine, and the account is stale
    let store = iam.store();
    store.iam_storage_api.save_iam_config(&ctx, &UserIdentity { version: 1, deleted: true, ..Default::default() }, &get_user_identity_path("bob", REG_USER), Vec::new()).await.unwrap();
    assert!(text(site.replication_item(&ctx, create("svc-orphan")).await.1).contains("predates a stored revision"), "an account of a revoked parent is not sent");

    // an account that expired while the cleanup of expired records is off is stale as well
    rewrite_service_account(&server, "svc-expired", |identity| identity.credentials.expiration = Timestamp::now() - Duration::from_secs(60)).await;
    let cleanup_off = with_iam_expiration_cleanup(&ctx);
    cleanup_off.value::<std::sync::Arc<IamExpirationCleanupState>>().unwrap().failed.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(text(site.replication_item(&cleanup_off, create("svc-expired")).await.1).contains("predates a stored revision"), "an account that expired is not sent");

    // a token that cannot be read is no reason to take the account for sent
    rewrite_service_account(&server, "svc-damaged", |identity| identity.credentials.session_token = "not-a-token".into()).await;
    let damaged = text(site.replication_item(&ctx, create("svc-damaged")).await.1);
    assert!(!damaged.contains("predates a stored revision"), "{damaged}");
}
