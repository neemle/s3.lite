use super::test_support::{iam_before_first_load, iam_over_client, local_iam, memory_client_with_watch, stored_client, stored_iam_for};
use crate::ports::iam::IamConfigWatcher;
use crate::{admin_types, IamGroupReload, IamPeerReload, IamRefreshStatistics, IamRevocationRecords, NewServiceAccountOpts};
use crate::{IamWatchEvent, MappedPolicyKey, REG_USER, SRV_USERS_SYS_TYPE, IAM_CONFIG_PREFIX};
use crate::{get_group_info_path, get_mapped_policy_path, get_policy_doc_path, get_user_identity_path};
use crate::pkg::policy;
use s3lite_ctx::Ctx;
use s3lite_etcd::RawEvent;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

struct PendingChanges(Vec<IamWatchEvent>);

impl IamConfigWatcher for PendingChanges {
    fn watch(self: Arc<Self>, _: &Ctx, prefix: &str) -> mpsc::Receiver<IamWatchEvent> {
        assert_eq!(prefix, IAM_CONFIG_PREFIX);
        let (sender, receiver) = mpsc::channel(self.0.len());
        for event in &self.0 {
            sender.try_send(event.clone()).unwrap();
        }
        receiver
    }
}

fn created(key_path: String) -> IamWatchEvent {
    IamWatchEvent { key_path, is_created: true }
}

fn reader_request() -> admin_types::AddOrUpdateUserReq {
    admin_types::AddOrUpdateUserReq {
        secret_key: "unit-cache-reader-key".to_owned(),
        status: admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    }
}

fn audit_policy() -> policy::Policy {
    policy::Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Allow","Action":"s3:ListBucket","Resource":"arn:aws:s3:::audit"
    }]}"#).unwrap()
}

#[tokio::test]
async fn the_iam_watcher_continues_loading_after_a_corrupt_policy_event() {
    let writer = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let client = stored_client(&writer);
    let peer = iam_over_client(client.clone(), SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    writer.create_user(&ctx, "reader", reader_request()).await.unwrap();
    writer.add_users_to_group(&ctx, "auditors", vec!["reader".into()]).await.unwrap();
    writer.set_policy(&ctx, "audit", audit_policy()).await.unwrap();
    let key = MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false };
    writer.policy_db_set(&ctx, key, "audit").await.unwrap();
    let corrupt = get_policy_doc_path("damaged");
    client.put(&corrupt, b"{", None).await.unwrap();

    let watcher = PendingChanges(vec![
        created(corrupt),
        created(get_user_identity_path("reader", REG_USER)),
        created(get_group_info_path("auditors")),
        created(get_policy_doc_path("audit")),
        created(get_mapped_policy_path(key.name, key.user_type, key.is_group)),
    ]);
    assert!(!peer.identity_record("reader").unwrap().1);
    peer.watch_iam_config(&ctx, Arc::new(watcher)).await;
    assert!(peer.identity_record("reader").unwrap().1);
    assert_eq!(peer.get_group_description("auditors").await.unwrap().members, ["reader"]);
    assert_eq!(peer.policy_db_get("reader", &[]).await.unwrap(), ["audit"]);
    assert!(peer.info_policy("damaged").is_err());
}

#[tokio::test(start_paused = true)]
async fn a_supervised_iam_watcher_uses_remote_changes_to_refresh_the_peer_cache() {
    let (client, changes, _) = memory_client_with_watch();
    let writer = iam_over_client(client.clone(), SRV_USERS_SYS_TYPE.get()).await;
    let peer = Arc::new(iam_over_client(client, SRV_USERS_SYS_TYPE.get()).await);
    let ctx = Ctx::background().child();
    let key = "report-reader";
    let path = format!("test/{}", get_user_identity_path(key, REG_USER)).into_bytes();
    assert!(peer.has_watcher());
    peer.start_iam_watcher(&ctx);

    writer.create_user(&ctx, key, reader_request()).await.unwrap();
    assert!(!peer.identity_record(key).unwrap().1);
    changes.send(vec![RawEvent::Put(path.clone())]).await.unwrap();
    tokio::time::timeout(Duration::from_secs(4), async {
        while !peer.identity_record(key).unwrap().1 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.unwrap();

    writer.delete_user(&ctx, key, true).await.unwrap();
    assert!(peer.identity_record(key).unwrap().1);
    changes.send(vec![RawEvent::Put(path)]).await.unwrap();
    tokio::time::timeout(Duration::from_secs(4), async {
        while peer.identity_record(key).unwrap().1 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.unwrap();
    ctx.cancel();
}

#[tokio::test]
async fn replication_notifications_refresh_cached_identity_policy_and_group_records() {
    let writer = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let observer = iam_over_client(stored_client(&writer), SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    let reload: &dyn IamPeerReload = &observer;
    let groups: &dyn IamGroupReload = &observer;
    writer.create_user(&ctx, "reader", reader_request()).await.unwrap();
    writer.add_users_to_group(&ctx, "auditors", vec!["reader".into()]).await.unwrap();
    writer.set_policy(&ctx, "audit", audit_policy()).await.unwrap();
    let key = MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false };
    writer.policy_db_set(&ctx, key, "audit").await.unwrap();
    reload.load_user_by_access_key(&ctx, key.name, key.user_type).await.unwrap();
    reload.load_policy(&ctx, "audit").await.unwrap();
    reload.load_policy_mapping(&ctx, key.name, key.user_type, key.is_group).await.unwrap();
    groups.load_group(&ctx, "auditors").await.unwrap();
    assert_eq!(observer.get_user_info(&ctx, "reader").await.unwrap().member_of, ["auditors"]);

    writer.delete_user(&ctx, "reader", false).await.unwrap();
    reload.load_user_after_delete(&ctx, "reader").await.unwrap();
    assert!(!observer.identity_record("reader").unwrap().1);
    assert!(observer.get_group_description("auditors").await.unwrap().members.is_empty());
    assert!(observer.revocation_record_count().unwrap() > 0);
}

#[tokio::test]
async fn a_service_account_notice_loads_the_persisted_identity_on_a_peer() {
    let writer = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let peer = iam_over_client(stored_client(&writer), SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    writer.create_user(&ctx, "reader", reader_request()).await.unwrap();
    let key = "report-service";
    let options = NewServiceAccountOpts {
        access_key: key.to_owned(),
        secret_key: "unit-cache-service-key".into(),
        ..Default::default()
    };
    let (_, updated_at) = writer.new_service_account(&ctx, "reader", Vec::new(), options).await.unwrap();
    assert!(!peer.identity_record(key).unwrap().1);

    let reload: &dyn IamPeerReload = &peer;
    reload.load_service_account(&ctx, key).await.unwrap();
    let (identity, found) = peer.identity_record(key).unwrap();
    assert!(found);
    assert_eq!(identity.updated_at, updated_at);
    assert_eq!(identity.credentials.parent_user, "reader");

    let uninitialized = local_iam();
    let reload: &dyn IamPeerReload = &uninitialized;
    let error = reload.load_service_account(&ctx, key).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &crate::PeerError::ServerNotInitialized));
}

#[tokio::test]
async fn a_failed_periodic_iam_reload_keeps_the_last_committed_policy_cache() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    let stats: &dyn IamRefreshStatistics = &iam;
    assert!(iam.ready_for_decisions());
    assert_eq!(stats.total_refresh_successes(), 1);
    let last_success = stats.last_refresh_time_unix_nano();
    let last_success_duration = stats.last_refresh_duration_milliseconds();
    iam.set_policy(&ctx, "audit", audit_policy()).await.unwrap();
    let client = stored_client(&iam);
    let corrupted = get_policy_doc_path("damaged");
    client.put(&corrupted, b"{", None).await.unwrap();

    iam.refresh_once(&ctx).await;
    assert_eq!(stats.total_refresh_failures(), 1);
    assert_eq!(stats.total_refresh_successes(), 1);
    assert_eq!(stats.last_refresh_time_unix_nano(), last_success);
    assert_eq!(stats.last_refresh_duration_milliseconds(), last_success_duration);
    assert!(iam.info_policy("audit").is_ok());

    client.delete(&corrupted).await.unwrap();
    iam.refresh_once(&ctx).await;
    assert_eq!(stats.total_refresh_successes(), 2);
    assert!(stats.last_refresh_time_unix_nano() >= last_success);
}

#[tokio::test]
async fn user_info_can_load_a_recent_identity_before_or_after_the_first_cache_refresh() {
    let writer = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let client = stored_client(&writer);
    let starting = iam_before_first_load(client.clone(), SRV_USERS_SYS_TYPE.get());
    let ready = iam_over_client(client, SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    writer.create_user(&ctx, "recent-reader", reader_request()).await.unwrap();

    assert!(!starting.ready_for_decisions());
    assert!(ready.ready_for_decisions());
    for observer in [&starting, &ready] {
        let missing = observer.get_user_info(&ctx, "missing-reader").await.err().unwrap();
        assert!(s3lite_errkit::has(&missing, &crate::IamError::NoSuchUser));
        let invalid = observer.get_user_info(&ctx, "").await.err().unwrap();
        assert!(s3lite_errkit::has(&invalid, &crate::RequestError::InvalidArgument));
        assert!(!observer.identity_record("recent-reader").unwrap().1);
        let info = observer.get_user_info(&ctx, "recent-reader").await.unwrap();
        assert_eq!(info.status, admin_types::ACCOUNT_ENABLED);
        assert!(observer.identity_record("recent-reader").unwrap().1);
    }
}

#[tokio::test]
async fn policy_administration_reports_an_uninitialized_store() {
    let iam = local_iam();
    let ctx = Ctx::background();
    for error in [
        iam.info_policy("readonly").err().unwrap(),
        iam.list_policies(&ctx, "").await.err().unwrap(),
        iam.list_policy_docs(&ctx, "").await.err().unwrap(),
        iam.current_policies("audit").await.err().unwrap(),
        iam.set_policy(&ctx, "audit", audit_policy()).await.err().unwrap(),
        iam.revoke_tokens(&ctx, "reader", "").await.err().unwrap(),
    ] {
        assert!(s3lite_errkit::has(&error, &crate::PeerError::ServerNotInitialized));
    }
}

#[tokio::test]
async fn a_peer_policy_delete_refreshes_the_cache_to_a_newer_recreated_policy() {
    let writer = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    writer.set_policy(&ctx, "audit", audit_policy()).await.unwrap();
    let peer = iam_over_client(stored_client(&writer), SRV_USERS_SYS_TYPE.get()).await;
    let original = peer.info_policy("audit").unwrap();
    writer.delete_policy(&ctx, "audit", true).await.unwrap();

    peer.delete_policy(&ctx, "audit", false).await.unwrap();
    let error = peer.info_policy("audit").err().unwrap();
    assert!(s3lite_errkit::has(&error, &crate::IamError::NoSuchPolicy));

    let replacement = super::administration_tests::report_policy();
    writer.set_policy(&ctx, "audit", replacement.clone()).await.unwrap();
    peer.delete_policy(&ctx, "audit", false).await.unwrap();
    let refreshed = peer.info_policy("audit").unwrap();
    assert_ne!(refreshed.policy, original.policy);
    assert_eq!(refreshed.policy, serde_json::to_vec(&replacement).unwrap());
}

#[tokio::test(start_paused = true)]
async fn the_config_watch_returns_once_the_store_watch_it_follows_is_released() {
    let (client, changes, released) = memory_client_with_watch();
    let writer = iam_over_client(client.clone(), SRV_USERS_SYS_TYPE.get()).await;
    let peer = Arc::new(iam_over_client(client, SRV_USERS_SYS_TYPE.get()).await);
    let ctx = Ctx::background().child();
    let key = "report-reader";
    peer.start_iam_watcher(&ctx);

    // The watch is live: a change made by a peer reaches this node through it.
    writer.create_user(&ctx, key, reader_request()).await.unwrap();
    let path = format!("test/{}", get_user_identity_path(key, REG_USER)).into_bytes();
    changes.send(vec![RawEvent::Put(path)]).await.unwrap();
    tokio::time::timeout(Duration::from_secs(4), async {
        while !peer.identity_record(key).unwrap().1 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.unwrap();
    assert!(!released.load(std::sync::atomic::Ordering::Relaxed));

    ctx.cancel();
    tokio::time::timeout(Duration::from_secs(4), async {
        while !released.load(std::sync::atomic::Ordering::Relaxed) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.unwrap();
    // The released store watch closes the event channel, and the config watch returns on it.
    tokio::time::sleep(Duration::from_secs(2)).await;
    tokio::task::yield_now().await;
    assert!(released.load(std::sync::atomic::Ordering::Relaxed));
}
