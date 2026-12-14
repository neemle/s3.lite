use s3lite_iam_store::AuthPorts;
use s3lite_iam_store::IAMEtcdStore;
use s3lite_iam_store::{
    IamCommittedCleanupError, IamRevisionError, IamRevisionTarget, IamUserRevocation, SRError, admin_types,
    iam_credential_survives_revocation, iam_replication_error, save_iam_revision, set_iam_parent_revocation_claim,
    with_iam_replication_time,
};
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_types::cmd::StorageError;
use s3lite_types::reloc::iam::{
    GroupInfo, REG_USER, STS_USER, UserIdentity, get_group_info_path, get_mapped_policy_path, get_user_identity_path,
    new_group_info, new_mapped_policy, new_user_identity,
};
use crate::etcd::{RangePause, local_etcd};
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use super::credential_workflows::{add_reader, local_iam_sys};
use super::policy_workflows::reports_policy;
use super::store_workflows::initialized_store;
use s3lite_iam_store::internal::auth;
use s3lite_time::Timestamp;
use std::any::Any;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_secs_nanos(seconds, 0)
}

async fn write_replica_revision(
    store: &IAMEtcdStore,
    revision: Timestamp,
    path: &str,
    record: &mut (dyn Any + Send + Sync),
) -> anyhow::Result<()> {
    let ctx = with_iam_replication_time(&Ctx::background(), revision);
    save_iam_revision(&store.auth, &ctx, store, IamRevisionTarget { path, opts: Vec::new() }, record).await
}

#[tokio::test]
async fn an_older_peer_revocation_advances_the_boundary_of_a_recreated_user() {
    let (store, _) = local_etcd();
    let path = get_user_identity_path("reader", REG_USER);
    let recreated = at(1_700_000_010);
    let revoked = at(1_700_000_005);
    let credentials = auth::create_credentials("reader", "unit-test-recreated-secret").unwrap();
    let mut live = new_user_identity(credentials);
    write_replica_revision(&store, recreated.clone(), &path, &mut live).await.unwrap();

    let mut revocation = IamUserRevocation::default();
    let error = write_replica_revision(&store, revoked.clone(), &path, &mut revocation).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamRevisionError::RevocationRetained));
    assert!(revocation.retained);

    let mut saved = UserIdentity::default();
    store.load_iam_config(&Ctx::background(), &mut saved, &path).await.unwrap();
    assert!(!saved.deleted);
    assert_eq!(saved.updated_at, recreated);
    assert_eq!(saved.revoked_before, revoked);
    assert_eq!(saved.credentials.secret_key, "unit-test-recreated-secret");

    let error = write_replica_revision(&store, revoked, &path, &mut revocation).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate));
}

#[tokio::test]
async fn the_prior_expiry_is_retained_when_a_delayed_sts_revocation_wins() {
    let (store, _) = local_etcd();
    let ctx = Ctx::background();
    let expiry = Timestamp::now().0.timestamp() + 900;
    let root = auth::create_credentials("local-root", crate::keys::session_signing_key()).unwrap();
    *store.auth.active_cred().write() = root.clone();
    let mut claims = serde_json::Map::from_iter([("exp".into(), serde_json::json!(expiry))]);
    let mut credentials = auth::create_new_credentials_with_metadata(
        "sts-key", "unit-test-sts-secret", &mut claims, &root.secret_key,
    ).unwrap();
    credentials.parent_user = root.access_key;
    let mut token = new_user_identity(credentials);
    let path = get_user_identity_path("sts-key", STS_USER);
    let created = at(1_700_000_010);
    write_replica_revision(&store, created.clone(), &path, &mut token).await.unwrap();

    let mut tombstone = UserIdentity { version: 1, deleted: true, ..Default::default() };
    write_replica_revision(&store, at(1_700_000_005), &path, &mut tombstone).await.unwrap();
    let mut saved = UserIdentity::default();
    store.load_iam_config(&ctx, &mut saved, &path).await.unwrap();
    assert!(saved.deleted);
    assert_eq!(saved.updated_at, created);
    assert!(saved.expires_at.is_after(at(expiry)));
    assert!(saved.credentials.secret_key.is_empty());

    let error = write_replica_revision(&store, at(1_700_000_011), &path, &mut token).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate));
}

#[tokio::test]
async fn a_repeated_peer_group_revocation_keeps_the_boundary_without_another_write() {
    let (store, backend) = local_etcd();
    let ctx = Ctx::background();
    let path = get_group_info_path("readers");
    let deleted_at = at(1_700_000_010);
    let mut deletion = GroupInfo { version: 1, deleted: true, ..Default::default() };
    write_replica_revision(&store, deleted_at.clone(), &path, &mut deletion).await.unwrap();
    let writes = backend.writes.load(Ordering::Relaxed);
    let mut duplicate = GroupInfo { version: 1, deleted: true, ..Default::default() };
    write_replica_revision(&store, deleted_at.clone(), &path, &mut duplicate).await.unwrap();
    assert_eq!(duplicate.revoked_before, deleted_at);
    assert_eq!(backend.writes.load(Ordering::Relaxed), writes);

    let mut stale = new_group_info(Vec::new());
    let error = write_replica_revision(&store, deleted_at, &path, &mut stale).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate));
    let error = write_replica_revision(&store, at(1_700_000_004), &path, &mut stale).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate));
    assert_eq!(backend.writes.load(Ordering::Relaxed), writes);
    let mut groups = HashMap::new();
    store.load_groups(&ctx, &mut groups).await.unwrap();
    assert!(groups.is_empty());
}

#[tokio::test]
async fn a_local_user_edit_after_a_future_peer_revision_remains_monotonic() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    let peer_time = Timestamp::now() + std::time::Duration::from_secs(60);
    let peer = with_iam_replication_time(&ctx, peer_time.clone());
    add_reader(&store, &peer, "reader").await;

    let updated = store.set_user_status(&ctx, "reader", admin_types::ACCOUNT_DISABLED).await.unwrap();
    let mut persisted = UserIdentity::default();
    let path = get_user_identity_path("reader", REG_USER);
    store.load_iam_config(&ctx, &mut persisted, &path).await.unwrap();
    assert!(updated.is_after(&peer_time));
    assert_eq!(persisted.updated_at, updated);
    assert_eq!(persisted.credentials.status, auth::ACCOUNT_OFF);
}

#[tokio::test]
async fn granting_a_policy_to_a_recreated_user_checks_the_committed_parent_boundary() {
    let (storage, backend) = local_etcd();
    let store = initialized_store(storage);
    let ctx = Ctx::background();
    let parent = get_user_identity_path("reader", REG_USER);
    let key = MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false };
    store.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    add_reader(&store, &ctx, key.name).await;
    let deleted_at = Timestamp::now() + std::time::Duration::from_secs(60);
    let deletion = with_iam_replication_time(&ctx, deleted_at.clone());
    let path = get_mapped_policy_path(key.name, key.user_type, key.is_group);
    let backend_key = format!("tenant/{path}").into_bytes();
    *backend.write_failure.lock().unwrap() = Some((backend_key, std::io::ErrorKind::ConnectionReset));
    let cleanup = store.delete_user(&deletion, key.name, REG_USER).await.unwrap_err();
    assert!(cleanup.downcast_ref::<IamCommittedCleanupError>().is_some());
    let error = store.policy_db_set(&ctx, key, "reports").await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate));

    let restored_at = deleted_at.clone() + std::time::Duration::from_secs(1);
    add_reader(&store, &with_iam_replication_time(&ctx, restored_at), key.name).await;
    assert_eq!(store.revision_index().get(&parent).revoked_before, deleted_at);
    let older = with_iam_replication_time(&ctx, deleted_at.clone());
    let mut mapping = new_mapped_policy("reports");
    let delayed = save_iam_revision(
        &store.auth, &older, store.iam_storage_api.as_ref(), IamRevisionTarget { path: &path, opts: vec![] }, &mut mapping,
    ).await.unwrap_err();
    assert!(s3lite_errkit::has(&delayed, &IamRevisionError::StaleUpdate));
    let granted = store.policy_db_set(&ctx, key, "reports").await.unwrap();
    assert!(granted.is_after(&deleted_at));
    assert_eq!(store.get_mapped_policy(key.name, false).0.policies, "reports");
}

#[tokio::test]
async fn signing_a_child_credential_reads_the_committed_parent_revocation_boundary() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    let parent = "reader";
    add_reader(&store, &ctx, parent).await;
    let mut claims = HashMap::new();
    let storage = store.iam_storage_api.as_ref();
    set_iam_parent_revocation_claim(&store.auth, &ctx, storage, parent, &mut claims).await.unwrap();
    assert!(claims.is_empty());

    store.delete_user(&ctx, parent, REG_USER).await.unwrap();
    let path = get_user_identity_path(parent, REG_USER);
    let removed = store.revision_index().get(&path).revoked_before;
    let error = set_iam_parent_revocation_claim(&store.auth, &ctx, storage, parent, &mut claims)
        .await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate));

    add_reader(&store, &ctx, parent).await;
    set_iam_parent_revocation_claim(&store.auth, &ctx, storage, parent, &mut claims).await.unwrap();
    let credential = auth::Credentials { claims: claims.clone(), ..Default::default() };
    assert!(iam_credential_survives_revocation(&credential, removed));
    assert_eq!(claims.len(), 1);
    set_iam_parent_revocation_claim(&store.auth, &ctx, storage, "local-root", &mut claims).await.unwrap();
    assert!(claims.is_empty());
}

#[test]
fn replication_acknowledges_stale_writes_and_preserves_other_failures() {
    let stale = anyhow::Error::new(IamRevisionError::StaleUpdate);
    assert!(iam_replication_error(stale).is_none());
    let error = anyhow::Error::new(StorageError::FaultyDisk);
    let failure = iam_replication_error(error).unwrap().downcast::<SRError>().unwrap();
    assert!(s3lite_errkit::has(failure.cause.as_ref(), &StorageError::FaultyDisk));
}

#[tokio::test]
async fn canceling_a_pending_revision_lock_keeps_the_previous_credential_status() {
    let (backend, transport) = local_etcd();
    let store = Arc::new(initialized_store(backend));
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    let pending = Arc::new(RangePause::default());
    *transport.lock_pause.lock().unwrap() = Some(pending.clone());
    let operation = ctx.child();
    let editor = store.clone();
    let request = operation.clone();
    let changed = tokio::spawn(async move {
        editor.set_user_status(&request, "reader", admin_types::ACCOUNT_DISABLED).await
    });
    tokio::time::timeout(std::time::Duration::from_secs(3), pending.captured.notified()).await.unwrap();
    operation.cancel();
    let error = changed.await.unwrap().unwrap_err();
    assert!(s3lite_errkit::has(&error, &s3lite_ctx::CtxError::Canceled));
    assert_eq!(store.get_user_info("reader").await.unwrap().status, admin_types::ACCOUNT_ENABLED);
    let mut persisted = UserIdentity::default();
    let path = get_user_identity_path("reader", REG_USER);
    store.load_iam_config(&ctx, &mut persisted, &path).await.unwrap();
    assert_eq!(persisted.credentials.status, auth::ACCOUNT_ON);
}

#[tokio::test]
async fn a_corrupt_persisted_user_revision_prevents_replacing_the_record() {
    let (backend, transport) = local_etcd();
    let client = backend.client.clone();
    let store = initialized_store(backend);
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    let path = get_user_identity_path("reader", REG_USER);
    client.put(&path, b"{", None).await.unwrap();
    let writes = transport.writes.load(Ordering::Relaxed);
    let error = store.delete_user(&ctx, "reader", REG_USER).await.unwrap_err();
    assert!(error.downcast_ref::<serde_json::Error>().is_some());
    assert_eq!(transport.writes.load(Ordering::Relaxed), writes);
    assert_eq!(client.get(&path).await.unwrap().unwrap(), b"{");
    assert_eq!(store.get_user_info("reader").await.unwrap().status, admin_types::ACCOUNT_ENABLED);
}
