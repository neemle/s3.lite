use s3lite_iam_store::AuthPorts;
use s3lite_iam_store::new_iam_etcd_store;
use s3lite_iam_store::{IAMStoreSys, admin_types};
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_types::reloc::iam::{
    IAM_CONFIG_POLICIES_PREFIX, LDAP_USERS_SYS_TYPE, REG_USER, STS_USER, SVC_USER, get_user_identity_path,
};
use crate::etcd::{MemoryKv, PausedRange, RangePause, local_etcd};
use s3lite_ctx::Ctx;
use std::sync::Arc;
use super::credential_workflows::{add_reader, service_credentials, session_credentials};
use super::policy_workflows::reports_policy;
use super::store_workflows::initialized_store;
use s3lite_iam_store::internal::auth;
use s3lite_rt::singleflight::Group;

pub(super) fn peers() -> (IAMStoreSys, IAMStoreSys) {
    let (writer, peer, _) = peers_with_transport();
    (writer, peer)
}

fn peers_with_transport() -> (IAMStoreSys, IAMStoreSys, Arc<MemoryKv>) {
    let (backend, transport) = local_etcd();
    *backend.auth.active_cred().write() =
        auth::create_credentials("local-root", crate::keys::signing_key()).unwrap();
    let watcher = new_iam_etcd_store(
        backend.client.clone(), backend.users_sys_type.clone(), backend.auth,
    );
    let mut peer = initialized_store(watcher);
    peer.group = Some(Arc::new(Group::new()));
    peer.policy = Some(Arc::new(Group::new()));
    (initialized_store(backend), peer, transport)
}

#[tokio::test]
async fn a_peer_loads_an_identity_with_its_policy_then_observes_mapping_removal() {
    let (writer, peer) = peers();
    let ctx = Ctx::background();
    add_reader(&writer, &ctx, "reader").await;
    writer.set_policy(&ctx, "read-reports", reports_policy()).await.unwrap();
    let key = MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false };
    writer.policy_db_set(&ctx, key, "read-reports").await.unwrap();
    assert!(!peer.get_user("reader").1);

    peer.load_user_by_access_key(&ctx, "reader").await.unwrap();
    assert!(peer.get_user("reader").1);
    assert_eq!(peer.get_policy_doc("read-reports").unwrap().policy, reports_policy());
    assert_eq!(peer.policy_db_get("reader", &[]).await.unwrap(), ["read-reports"]);

    writer.policy_db_set(&ctx, key, "").await.unwrap();
    peer.policy_mapping_notification_handler(&ctx, "reader", false, REG_USER).await.unwrap();
    assert!(peer.policy_db_get("reader", &[]).await.unwrap().is_empty());
    assert!(peer.get_user("reader").1);
    peer.load_user_by_access_key(&ctx, "absent").await.unwrap();
    assert!(!peer.get_user("absent").1);
}

#[tokio::test]
async fn the_parent_deletion_notification_invalidates_peer_credentials_and_memberships() {
    let (writer, peer) = peers();
    let ctx = Ctx::background();
    add_reader(&writer, &ctx, "reader").await;
    writer.add_users_to_group(&ctx, "readers", vec!["reader".into()]).await.unwrap();
    writer.add_service_account(&ctx, service_credentials("reader")).await.unwrap();
    let temp = session_credentials(&writer, "report-token", "reader", "report-job");
    writer.set_temp_user(&ctx, "report-token", temp, "").await.unwrap();
    peer.load_user_by_access_key(&ctx, "service-key").await.unwrap();
    peer.load_user_by_access_key(&ctx, "report-token").await.unwrap();
    peer.group_notification_handler(&ctx, "readers").await.unwrap();
    assert!(peer.get_user("service-key").1 && peer.get_user("report-token").1);
    assert_eq!(peer.get_group_description("readers").await.unwrap().members, ["reader"]);

    writer.delete_user(&ctx, "reader", REG_USER).await.unwrap();
    peer.user_deletion_notification_handler(&ctx, "reader").await.unwrap();
    for key in ["reader", "service-key", "report-token"] {
        assert!(!peer.get_user(key).1, "{key} was invalidated");
    }
    assert!(peer.list_sts_accounts(&ctx, "reader").await.unwrap().is_empty());
    assert!(peer.get_group_description("readers").await.unwrap().members.is_empty());
}

#[tokio::test]
async fn a_lazy_load_rereads_the_identity_if_a_writer_commits_during_its_storage_read() {
    let (backend, transport) = local_etcd();
    let store = Arc::new(initialized_store(backend));
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    let path = get_user_identity_path("reader", REG_USER);
    let barrier = pause_range(&transport, &path, false);
    let loader = store.clone();
    let load_ctx = ctx.clone();
    let reading = tokio::spawn(async move { loader.load_user_by_access_key(&load_ctx, "reader").await });
    tokio::time::timeout(std::time::Duration::from_secs(3), barrier.captured.notified()).await.unwrap();

    store.set_user_status(&ctx, "reader", admin_types::ACCOUNT_DISABLED).await.unwrap();
    barrier.resume.notify_one();
    reading.await.unwrap().unwrap();
    let (identity, found) = store.get_user("reader");
    assert!(found);
    assert_eq!(identity.credentials.status, auth::ACCOUNT_OFF);
    assert_eq!(store.get_user_info("reader").await.unwrap().status, admin_types::ACCOUNT_DISABLED);
}

fn pause_range(transport: &MemoryKv, path: &str, prefix: bool) -> Arc<RangePause> {
    let pause = Arc::new(RangePause::default());
    let key = format!("tenant/{path}").into_bytes();
    *transport.range_pause.lock().unwrap() = Some(PausedRange { key, prefix, pause: pause.clone() });
    pause
}

#[tokio::test]
async fn a_deferred_cache_swap_still_evicts_the_tombstone_found_during_the_reload() {
    let (writer, peer, transport) = peers_with_transport();
    let ctx = Ctx::background();
    add_reader(&writer, &ctx, "reader").await;
    let session = session_credentials(&writer, "report-token", "reader", "report-job");
    writer.set_temp_user(&ctx, "report-token", session, "").await.unwrap();
    peer.load_user_by_access_key(&ctx, "report-token").await.unwrap();
    assert!(peer.get_user("report-token").1);
    let peer = Arc::new(peer);
    let expires = s3lite_time::Timestamp::now() + std::time::Duration::from_secs(900);
    writer.revoke_temp_user(&ctx, "report-token", expires).await.unwrap();

    let barrier = pause_range(&transport, IAM_CONFIG_POLICIES_PREFIX, true);
    let reader = peer.clone();
    let load_ctx = ctx.clone();
    let reloaded = tokio::spawn(async move { reader.load_iam_cache(&load_ctx, false).await });
    tokio::time::timeout(std::time::Duration::from_secs(3), barrier.captured.notified()).await.unwrap();
    add_reader(&peer, &ctx, "local-writer").await;
    let latest_cache_write = peer.rlock().updated_at;
    barrier.resume.notify_one();
    reloaded.await.unwrap().unwrap();
    assert_eq!(peer.rlock().updated_at, latest_cache_write);
    assert!(peer.get_user("local-writer").1);
    assert!(!peer.get_user("report-token").1);
}

#[tokio::test]
async fn lazy_loading_a_directory_service_account_fetches_the_sts_parent_policy() {
    let (mut backend, _) = local_etcd();
    backend.users_sys_type = LDAP_USERS_SYS_TYPE.to_owned();
    let peer_backend = new_iam_etcd_store(
        backend.client.clone(), backend.users_sys_type.clone(), backend.auth,
    );
    let writer = initialized_store(backend);
    let peer = initialized_store(peer_backend);
    let ctx = Ctx::background();
    let parent = "uid=reader,dc=example";
    writer.set_policy(&ctx, "read-reports", reports_policy()).await.unwrap();
    let key = MappedPolicyKey { name: parent, user_type: STS_USER, is_group: false };
    writer.policy_db_set(&ctx, key, "read-reports").await.unwrap();
    writer.add_service_account(&ctx, service_credentials(parent)).await.unwrap();

    peer.load_user_by_access_key(&ctx, "service-key").await.unwrap();
    assert_eq!(peer.get_user("service-key").0.credentials.parent_user, parent);
    let cache = peer.rlock();
    assert_eq!(cache.iam_sts_policy_map.get(parent).unwrap().policies, "read-reports");
    assert!(!cache.iam_user_policy_map.contains_key(parent));
}

#[tokio::test]
async fn user_notifications_load_regular_service_and_temporary_identity_mappings() {
    let (writer, peer) = peers();
    let ctx = Ctx::background();
    add_reader(&writer, &ctx, "reader").await;
    writer.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    let key = MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false };
    writer.policy_db_set(&ctx, key, "reports").await.unwrap();
    writer.add_service_account(&ctx, service_credentials("reader")).await.unwrap();
    let session = session_credentials(&writer, "report-token", "reader", "report-job");
    writer.set_temp_user(&ctx, "report-token", session, "reports").await.unwrap();

    for (key, kind) in [("reader", REG_USER), ("service-key", SVC_USER), ("report-token", STS_USER)] {
        assert!(!peer.get_user(key).1);
        peer.user_notification_handler(&ctx, key, kind).await.unwrap();
        assert!(peer.get_user(key).1);
    }
    let cache = peer.rlock();
    assert_eq!(cache.iam_user_policy_map.get("reader").unwrap().policies, "reports");
    assert_eq!(cache.iam_sts_policy_map.get("reader").unwrap().policies, "reports");
}

#[tokio::test]
async fn a_disabled_parent_blocks_the_cached_sts_session_until_reenabled() {
    let store = super::credential_workflows::local_iam_sys();
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    let session = session_credentials(&store, "report-token", "reader", "report-job");
    store.set_temp_user(&ctx, "report-token", session, "").await.unwrap();
    store.set_user_status(&ctx, "reader", admin_types::ACCOUNT_DISABLED).await.unwrap();
    assert!(!store.get_user("report-token").1);
    assert_eq!(store.list_sts_accounts(&ctx, "reader").await.unwrap().len(), 1);

    store.set_user_status(&ctx, "reader", admin_types::ACCOUNT_ENABLED).await.unwrap();
    assert!(store.get_user("report-token").1);
}

#[tokio::test]
async fn a_group_deletion_notification_drops_its_cached_memberships_and_policy() {
    let (writer, peer) = peers();
    let ctx = Ctx::background();
    add_reader(&writer, &ctx, "reader").await;
    writer.add_users_to_group(&ctx, "readers", vec!["reader".into()]).await.unwrap();
    writer.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    let key = MappedPolicyKey { name: "readers", user_type: REG_USER, is_group: true };
    writer.policy_db_set(&ctx, key, "reports").await.unwrap();
    peer.load_iam_cache(&ctx, true).await.unwrap();
    assert_eq!(peer.get_user_info("reader").await.unwrap().member_of, ["readers"]);
    assert!(peer.get_mapped_policy("readers", true).1);

    writer.remove_users_from_group(&ctx, "readers", vec!["reader".into()]).await.unwrap();
    writer.remove_users_from_group(&ctx, "readers", Vec::new()).await.unwrap();
    peer.group_notification_handler(&ctx, "readers").await.unwrap();
    assert!(peer.get_user_info("reader").await.unwrap().member_of.is_empty());
    assert!(!peer.get_mapped_policy("readers", true).1);
    assert!(peer.list_cached_groups(&ctx).await.unwrap().is_empty());
}
