use s3lite_etcd::cmd::Options;
use s3lite_iam_store::{IAMObjectStore, IAMStoreSys, IamRevisionError, admin_types, with_iam_replication_time};
use s3lite_ports::cmd::iam_cache::IamCache;
use s3lite_ports::ports::iam::{IAMStorageAPI, MappedPolicyKey};
use s3lite_types::reloc::iam::{
    GroupInfo, IAMUserType, IamRevision, IamRevisionIndex, MappedPolicyMap, PolicyDoc, REG_USER, STS_USER, SVC_USER,
    UserIdentity, UsersSysType, get_mapped_policy_path, get_user_identity_path, new_mapped_policy, new_user_identity,
};
use crate::object::{audit_policy, local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_iam_store::internal::auth;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use std::collections::HashMap;
use std::sync::Arc;
use super::admin_endpoints::{service_credentials, temporary_credentials};
use s3lite_iam_store::iam_revision::IAM_PARENT_REVOCATION_CLAIM;
use anyhow::Result;
use std::any::Any;

// Deleting an account and the credentials derived from it: which revocation
// boundary the cleanup uses, which child outlives it, and what a write that
// cannot be made reports.

#[tokio::test]
async fn deleting_a_service_account_the_drive_refuses_to_write_reports_the_failure() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    store.add_service_account(&ctx, service_credentials("svc-key", "boss", "boss-subject", "", crate::keys::service_secret())).await.unwrap();
    objects.fail_next_write(&get_user_identity_path("svc-key", SVC_USER), StorageError::FaultyDisk);

    let error = store.delete_user(&ctx, "svc-key", SVC_USER).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
    assert!(store.rlock().iam_users_map.contains_key("svc-key"), "an account whose tombstone was refused stays cached");
}

#[tokio::test]
async fn deleting_a_service_account_without_a_revocation_boundary_uses_the_record_time() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    store.add_service_account(&ctx, service_credentials("svc-key", "boss", "boss-subject", "", crate::keys::service_secret())).await.unwrap();

    store.delete_user(&ctx, "svc-key", SVC_USER).await.unwrap();

    let path = get_user_identity_path("svc-key", SVC_USER);
    assert!(objects.record(&path).is_some(), "the account was deleted durably");
    let cache = store.rlock();
    assert!(!cache.iam_users_map.contains_key("svc-key"));
}

#[tokio::test]
async fn a_credential_issued_after_the_parent_revocation_outlives_the_deletion() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let request = admin_types::AddOrUpdateUserReq { secret_key: "unit-test-boss-secret".into(), status: admin_types::ACCOUNT_ENABLED, ..Default::default() };
    store.add_user(&ctx, "boss", request).await.unwrap();
    let mut child = service_credentials("svc-child", "boss", "boss-subject", "", crate::keys::service_secret());
    child.claims.insert(IAM_PARENT_REVOCATION_CLAIM.to_string(), serde_json::Value::String(Timestamp::from_secs_nanos(4_000_000_000, 0).to_rfc3339_nano()));
    store.lock().await.iam_users_map.insert("svc-child".to_string(), new_user_identity(child));

    store.delete_user(&ctx, "boss", REG_USER).await.unwrap();

    let cache = store.rlock();
    assert!(!cache.iam_users_map.contains_key("boss"));
    assert!(cache.iam_users_map.contains_key("svc-child"), "the child proves it was issued after this revocation, so deleting the parent must not remove it");
}

#[tokio::test]
async fn an_expiring_service_account_is_dropped_from_the_cache_without_a_tombstone() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let request = admin_types::AddOrUpdateUserReq { secret_key: "unit-test-boss-secret".into(), status: admin_types::ACCOUNT_ENABLED, ..Default::default() };
    store.add_user(&ctx, "boss", request).await.unwrap();
    let mut child = service_credentials("expiring-svc", "boss", "boss-subject", "", crate::keys::service_secret());
    child.expiration = Timestamp::from_secs_nanos(4_000_000_000, 0);
    store.lock().await.iam_users_map.insert("expiring-svc".to_string(), new_user_identity(child));

    store.delete_user(&ctx, "boss", REG_USER).await.unwrap();

    let cache = store.rlock();
    assert!(!cache.iam_users_map.contains_key("expiring-svc"), "the child of the deleted parent is gone from the cache");
    assert!(objects.record(&get_user_identity_path("expiring-svc", SVC_USER)).is_none(), "a credential that lapses on its own needs no permanent tombstone");
}

#[tokio::test]
async fn a_replicated_token_older_than_the_stored_one_is_not_written_again() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let credentials = temporary_credentials(store.auth, "tok-a", "boss");
    store.set_temp_user(&ctx, "tok-a", credentials, "").await.unwrap();

    let older = with_iam_replication_time(&ctx, Timestamp::from_secs_nanos(1_700_000_000, 0));
    let credentials = temporary_credentials(store.auth, "tok-a", "boss");
    let error = store.set_temp_user(&older, "tok-a", credentials, "").await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate), "{error:#}");
}

#[tokio::test]
async fn a_temporary_credential_whose_token_cannot_be_read_is_refused() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let mut credentials = auth::create_credentials("tok-b", crate::keys::token_secret()).unwrap();
    credentials.session_token = "not-a-signed-token".to_string();
    credentials.expiration = Timestamp::from_secs_nanos(4_000_000_000, 0);
    credentials.parent_user = "boss".to_string();

    let error = store.set_temp_user(&ctx, "tok-b", credentials, "").await.unwrap_err();

    assert!(!store.rlock().iam_sts_accounts_map.contains_key("tok-b"), "a token nobody can read is not cached: {error:#}");
}

#[tokio::test]
async fn a_temporary_credential_whose_parent_revision_cannot_be_read_is_refused() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    objects.fail_next_read(&get_user_identity_path("boss", REG_USER), StorageError::FaultyDisk);
    let credentials = temporary_credentials(store.auth, "tok-c", "boss");

    let error = store.set_temp_user(&ctx, "tok-c", credentials, "").await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
}

#[tokio::test]
async fn a_session_policy_mapping_the_drive_refuses_to_write_reports_the_failure() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    store.set_policy(&ctx, "audit", audit_policy()).await.unwrap();
    objects.fail_next_write(&get_mapped_policy_path("boss", STS_USER, false), StorageError::FaultyDisk);
    let credentials = temporary_credentials(store.auth, "tok-d", "boss");

    let error = store.set_temp_user(&ctx, "tok-d", credentials, "audit").await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
    assert!(!store.rlock().iam_sts_policy_map.contains_key("boss"));
}

// The store port answers with a tombstone that carries no revocation boundary: the record says
// it is deleted and names the event it was written under, but nothing says what that revocation
// cuts off. The cleanup must then cut at the record time; a zero boundary would keep every
// grant and derived credential the deletion exists to remove.
struct TombstoneWithoutBoundary {
    inner: IAMObjectStore,
    path: String,
    record_time: Timestamp,
}

#[async_trait::async_trait]
impl IAMStorageAPI for TombstoneWithoutBoundary {
    fn as_any(&self) -> &dyn Any { self }
    fn cache_lock(&self) -> &Arc<parking_lot::RwLock<IamCache>> { &self.inner.iam_cache }
    fn get_users_sys_type(&self) -> UsersSysType { self.inner.get_users_sys_type() }
    async fn load_policy_doc(&self, ctx: &Ctx, policy: &str, map: &mut HashMap<String, PolicyDoc>) -> Result<()> { self.inner.load_policy_doc(ctx, policy, map).await }
    async fn load_policy_doc_with_retry(&self, ctx: &Ctx, policy: &str, map: &mut HashMap<String, PolicyDoc>, retries: i64) -> Result<()> { self.inner.load_policy_doc_with_retry(ctx, policy, map, retries).await }
    async fn load_policy_docs(&self, ctx: &Ctx, map: &mut HashMap<String, PolicyDoc>) -> Result<()> { self.inner.load_policy_docs(ctx, map).await }
    async fn load_user(&self, ctx: &Ctx, user: &str, user_type: IAMUserType, map: &mut HashMap<String, UserIdentity>) -> Result<()> { self.inner.load_user(ctx, user, user_type, map).await }
    async fn load_secret_key(&self, ctx: &Ctx, user: &str, user_type: IAMUserType) -> Result<String> { self.inner.load_secret_key(ctx, user, user_type).await }
    async fn load_users(&self, ctx: &Ctx, user_type: IAMUserType, map: &mut HashMap<String, UserIdentity>) -> Result<()> { self.inner.load_users(ctx, user_type, map).await }
    async fn load_group(&self, ctx: &Ctx, group: &str, map: &mut HashMap<String, GroupInfo>) -> Result<()> { self.inner.load_group(ctx, group, map).await }
    async fn load_groups(&self, ctx: &Ctx, map: &mut HashMap<String, GroupInfo>) -> Result<()> { self.inner.load_groups(ctx, map).await }
    async fn load_mapped_policy(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, mapping: &MappedPolicyMap) -> Result<()> { self.inner.load_mapped_policy(ctx, key, mapping).await }
    async fn load_mapped_policy_with_retry(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, mapping: &MappedPolicyMap, retries: i64) -> Result<()> { self.inner.load_mapped_policy_with_retry(ctx, key, mapping, retries).await }
    async fn load_mapped_policies(&self, ctx: &Ctx, user_type: IAMUserType, is_group: bool, mapping: &MappedPolicyMap) -> Result<()> { self.inner.load_mapped_policies(ctx, user_type, is_group, mapping).await }
    async fn save_iam_config(&self, ctx: &Ctx, item: &(dyn Any + Send + Sync), path: &str, opts: Vec<Options>) -> Result<()> { self.inner.save_iam_config(ctx, item, path, opts).await }
    async fn load_iam_config(&self, ctx: &Ctx, item: &mut (dyn Any + Send + Sync), path: &str) -> Result<()> {
        if path == self.path
            && let Some(revision) = item.downcast_mut::<IamRevision>() {
                *revision = IamRevision { deleted: true, updated_at: self.record_time.clone(), ..Default::default() };
                return Ok(());
            }
        self.inner.load_iam_config(ctx, item, path).await
    }
    async fn delete_iam_config(&self, ctx: &Ctx, path: &str) -> Result<()> { self.inner.delete_iam_config(ctx, path).await }
    fn revision_index(&self) -> Arc<IamRevisionIndex> { self.inner.index.clone() }
}

#[tokio::test]
async fn a_stored_tombstone_without_a_revocation_boundary_cleans_up_at_its_record_time() {
    let (storage, _) = local_objects();
    let record_time = Timestamp::from_secs_nanos(4_000_000_000, 0);
    let store = IAMStoreSys {
        auth: storage.auth,
        iam_storage_api: Arc::new(TombstoneWithoutBoundary { inner: storage, path: get_user_identity_path("boss", REG_USER), record_time }),
        write_mu: Default::default(),
        group: None,
        policy: None,
    };
    let ctx = Ctx::background();
    let mut mapping = new_mapped_policy("audit");
    mapping.updated_at = Timestamp::from_secs_nanos(3_000_000_000, 0);
    store.lock().await.iam_user_policy_map.insert("boss".to_string(), mapping);

    store.delete_user(&ctx, "boss", REG_USER).await.unwrap();

    let cache = store.rlock();
    assert!(!cache.iam_user_policy_map.contains_key("boss"), "the cleanup cuts at the record time of the tombstone, not at zero");
}
