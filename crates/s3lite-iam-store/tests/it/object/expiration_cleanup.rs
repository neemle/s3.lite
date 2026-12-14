use async_trait::async_trait;
use s3lite_etcd::cmd::{ConfigError, Options};
use s3lite_iam_store::{
    IAMObjectStore, IamExpirationCleanupState, best_effort_iam_expiration, expire_iamsts_config, marshal_iam_any,
    with_iam_expiration_cleanup,
};
use s3lite_ports::cmd::iam_cache::IamCache;
use s3lite_ports::ports::iam::{IAMStorageAPI, MappedPolicyKey};
use s3lite_types::reloc::iam::{
    GroupInfo, IAMUserType, IamRevisionIndex, MappedPolicy, MappedPolicyMap, PolicyDoc, STS_USER, UserIdentity,
    UsersSysType, get_mapped_policy_path, get_user_identity_path, new_mapped_policy, new_user_identity,
};
use crate::object::{fixture, local_objects};
use s3lite_ctx::Ctx;
use s3lite_types::cmd::StorageError;
use s3lite_types::domain::types::IamError;
use std::collections::HashMap;
use std::sync::Arc;
use anyhow::Result;
use s3lite_time::Timestamp;
use std::any::Any;
use std::sync::atomic::Ordering;

// What the optional reclamation of an expired session does when storage refuses it.

async fn expired_session_store() -> (IAMObjectStore, Arc<fixture::MemoryObjects>, String) {
    let (storage, objects) = local_objects();
    let ctx = Ctx::background();
    let path = get_user_identity_path("expired-session", STS_USER);
    let mut credentials = s3lite_iam_store::internal::auth::create_credentials("expired-session", "unit-test-session-secret").unwrap();
    credentials.expiration = Timestamp::now() - std::time::Duration::from_secs(60);
    storage.save_iam_config(&ctx, &new_user_identity(credentials), &path, Vec::new()).await.unwrap();
    storage.save_iam_config(&ctx, &new_mapped_policy("audit"), &get_mapped_policy_path("expired-session", STS_USER, false), Vec::new()).await.unwrap();
    (storage, objects, path)
}

#[tokio::test]
async fn an_absent_sts_mapping_is_tolerated_and_the_expired_record_is_still_removed() {
    let (storage, _, path) = expired_session_store().await;
    let ctx = Ctx::background();
    storage.delete_iam_config(&ctx, &get_mapped_policy_path("expired-session", STS_USER, false)).await.unwrap();

    expire_iamsts_config(&ctx, &storage, &path).await.unwrap();

    let (_, loaded) = storage.load_user_identity(&ctx, "expired-session", STS_USER).await;
    assert!(s3lite_errkit::has(&loaded.unwrap_err(), &IamError::NoSuchUser), "the record is gone");
}

#[tokio::test]
async fn a_sts_mapping_delete_that_fails_for_another_reason_is_reported() {
    let (storage, objects, path) = expired_session_store().await;
    let ctx = Ctx::background();
    objects.fail_next_delete(&get_mapped_policy_path("expired-session", STS_USER, false), StorageError::FaultyDisk);

    let error = expire_iamsts_config(&ctx, &storage, &path).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
}

// The expiry takes the store port, so a store that reports the mapping as already gone is a
// valid input: the idempotent answer is that the expiry succeeded, and it must still remove
// the expired record and must not touch the mapping again.
struct MappingAlreadyGone {
    inner: IAMObjectStore,
    mapping: String,
}

#[async_trait::async_trait]
impl IAMStorageAPI for MappingAlreadyGone {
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
    async fn load_iam_config(&self, ctx: &Ctx, item: &mut (dyn Any + Send + Sync), path: &str) -> Result<()> { self.inner.load_iam_config(ctx, item, path).await }
    async fn delete_iam_config(&self, ctx: &Ctx, path: &str) -> Result<()> {
        if path == self.mapping {
            return Err(anyhow::Error::new(ConfigError::NotFound));
        }
        self.inner.delete_iam_config(ctx, path).await
    }
    fn revision_index(&self) -> Arc<IamRevisionIndex> { self.inner.index.clone() }
}

#[tokio::test]
async fn an_sts_mapping_a_store_reports_as_already_gone_still_lets_the_record_expire() {
    let (storage, _, path) = expired_session_store().await;
    let mapping = get_mapped_policy_path("expired-session", STS_USER, false);
    let store = MappingAlreadyGone { inner: storage, mapping: mapping.clone() };
    let ctx = Ctx::background();

    expire_iamsts_config(&ctx, &store, &path).await.unwrap();

    let (_, loaded) = store.inner.load_user_identity(&ctx, "expired-session", STS_USER).await;
    assert!(s3lite_errkit::has(&loaded.unwrap_err(), &IamError::NoSuchUser), "the expired record is removed even though the mapping delete said it already was");
    let mut kept = MappedPolicy::default();
    store.inner.load_iam_config(&ctx, &mut kept, &mapping).await.unwrap();
    assert_eq!(kept.policies, "audit", "a mapping reported as gone is not chased or rewritten");
}

#[tokio::test]
async fn a_failed_expiration_stops_the_reclamation_of_the_rest_of_the_scan() {
    let (storage, objects, path) = expired_session_store().await;
    let ctx = with_iam_expiration_cleanup(&Ctx::background());
    objects.fail_next_delete(&get_mapped_policy_path("expired-session", STS_USER, false), StorageError::FaultyDisk);

    best_effort_iam_expiration(&storage.auth, &ctx, &storage, &path).await;

    let state = ctx.value::<Arc<IamExpirationCleanupState>>().expect("the scan carries its cleanup state");
    assert!(state.failed.load(Ordering::SeqCst), "a failed expiration stops reclaiming the rest of the scan");
}

#[tokio::test]
async fn a_failed_expiration_outside_a_scan_leaves_the_record_for_the_next_one() {
    let (storage, objects, path) = expired_session_store().await;
    let ctx = Ctx::background();
    objects.fail_next_delete(&get_mapped_policy_path("expired-session", STS_USER, false), StorageError::FaultyDisk);

    best_effort_iam_expiration(&storage.auth, &ctx, &storage, &path).await;

    let mut stored = UserIdentity::default();
    storage.load_iam_config(&ctx, &mut stored, &path).await.unwrap();
    assert!(!stored.deleted, "a load without a scan state keeps the expired record instead of failing anything");
}

// A tombstone written by a revocation carries no expiry date: nothing here may
// reclaim it, so the record a peer still asks for stays where it is.
#[tokio::test]
async fn a_deleted_sts_tombstone_without_an_expiry_date_is_left_where_it_is() {
    let (store, objects) = local_objects();
    let ctx = with_iam_expiration_cleanup(&Ctx::background());
    let path = get_user_identity_path("revoked-token", STS_USER);
    objects.insert(&path, marshal_iam_any(&UserIdentity { version: 1, deleted: true, ..Default::default() }).unwrap(), Timestamp::now());

    let (loaded, error) = store.load_user_identity(&ctx, "revoked-token", STS_USER).await;
    assert!(s3lite_errkit::has(&error.unwrap_err(), &IamError::NoSuchUser));
    assert!(loaded.credentials.access_key.is_empty());

    let mut again = UserIdentity::default();
    store.load_iam_config(&Ctx::background(), &mut again, &path).await.unwrap();
    assert!(again.deleted, "a revoked token has no expiry to reclaim: its tombstone is kept");
}
