use async_trait::async_trait;
use s3lite_etcd::cmd::Options;
use s3lite_iam_store::{IAMObjectStore, IAMStoreSys, IamRevisionError, admin_types, with_iam_replication_time};
use s3lite_ports::cmd::iam_cache::IamCache;
use s3lite_ports::ports::iam::{IAMStorageAPI, MappedPolicyKey};
use s3lite_types::reloc::iam::{
    GroupInfo, IAMUserType, IamRevisionIndex, MappedPolicyMap, PolicyDoc, REG_USER, STATUS_ENABLED, UserIdentity,
    UsersSysType, get_group_info_path,
};
use crate::object::{audit_policy, local_objects, object_store_sys};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use s3lite_types::domain::types::IamError;
use std::collections::HashMap;
use std::sync::Arc;
use anyhow::Result;
use std::sync::atomic::{AtomicUsize, Ordering};

// Group reloads over the object backend: what a replicated group change refuses,
// what a group this node does not hold reports, and what a group read or write
// that cannot be made reports.

// A drive that answers the first read of a group record and refuses the second,
// as a pool that went away between two reads of the same request.
struct SecondGroupReadFails {
    inner: IAMObjectStore,
    group_reads: AtomicUsize,
}

#[async_trait::async_trait]
impl IAMStorageAPI for SecondGroupReadFails {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn cache_lock(&self) -> &Arc<parking_lot::RwLock<IamCache>> { &self.inner.iam_cache }
    fn get_users_sys_type(&self) -> UsersSysType { self.inner.get_users_sys_type() }
    async fn load_policy_doc(&self, ctx: &Ctx, policy: &str, map: &mut HashMap<String, PolicyDoc>) -> Result<()> { self.inner.load_policy_doc(ctx, policy, map).await }
    async fn load_policy_doc_with_retry(&self, ctx: &Ctx, policy: &str, map: &mut HashMap<String, PolicyDoc>, retries: i64) -> Result<()> { self.inner.load_policy_doc_with_retry(ctx, policy, map, retries).await }
    async fn load_policy_docs(&self, ctx: &Ctx, map: &mut HashMap<String, PolicyDoc>) -> Result<()> { self.inner.load_policy_docs(ctx, map).await }
    async fn load_user(&self, ctx: &Ctx, user: &str, user_type: IAMUserType, map: &mut HashMap<String, UserIdentity>) -> Result<()> { self.inner.load_user(ctx, user, user_type, map).await }
    async fn load_secret_key(&self, ctx: &Ctx, user: &str, user_type: IAMUserType) -> Result<String> { self.inner.load_secret_key(ctx, user, user_type).await }
    async fn load_users(&self, ctx: &Ctx, user_type: IAMUserType, map: &mut HashMap<String, UserIdentity>) -> Result<()> { self.inner.load_users(ctx, user_type, map).await }
    async fn load_group(&self, ctx: &Ctx, group: &str, map: &mut HashMap<String, GroupInfo>) -> Result<()> {
        if self.group_reads.fetch_add(1, Ordering::Relaxed) >= 1 {
            return Err(StorageError::FaultyDisk.into());
        }
        self.inner.load_group(ctx, group, map).await
    }
    async fn load_groups(&self, ctx: &Ctx, map: &mut HashMap<String, GroupInfo>) -> Result<()> { self.inner.load_groups(ctx, map).await }
    async fn load_mapped_policy(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, mapping: &MappedPolicyMap) -> Result<()> { self.inner.load_mapped_policy(ctx, key, mapping).await }
    async fn load_mapped_policy_with_retry(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, mapping: &MappedPolicyMap, retries: i64) -> Result<()> { self.inner.load_mapped_policy_with_retry(ctx, key, mapping, retries).await }
    async fn load_mapped_policies(&self, ctx: &Ctx, user_type: IAMUserType, is_group: bool, mapping: &MappedPolicyMap) -> Result<()> { self.inner.load_mapped_policies(ctx, user_type, is_group, mapping).await }
    async fn save_iam_config(&self, ctx: &Ctx, item: &(dyn std::any::Any + Send + Sync), path: &str, opts: Vec<Options>) -> Result<()> { self.inner.save_iam_config(ctx, item, path, opts).await }
    async fn load_iam_config(&self, ctx: &Ctx, item: &mut (dyn std::any::Any + Send + Sync), path: &str) -> Result<()> { self.inner.load_iam_config(ctx, item, path).await }
    async fn delete_iam_config(&self, ctx: &Ctx, path: &str) -> Result<()> { self.inner.delete_iam_config(ctx, path).await }
    fn revision_index(&self) -> Arc<IamRevisionIndex> { self.inner.index.clone() }
}

#[tokio::test]
async fn a_replicated_group_change_older_than_the_stored_group_is_refused() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    store.add_users_to_group(&ctx, "readers", Vec::new()).await.unwrap();

    let older = with_iam_replication_time(&ctx, Timestamp::from_secs_nanos(1_700_000_000, 0));
    let error = store.remove_users_from_group(&older, "readers", vec!["someone".to_string()]).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate), "{error:#}");
}

#[tokio::test]
async fn a_replicated_removal_from_a_group_this_node_does_not_hold_reports_the_group_gone() {
    let (storage, _) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    let request = admin_types::AddOrUpdateUserReq { secret_key: "unit-test-member-secret".into(), status: admin_types::ACCOUNT_ENABLED, ..Default::default() };
    store.add_user(&ctx, "member", request).await.unwrap();

    let older = with_iam_replication_time(&ctx, Timestamp::from_secs_nanos(1_700_000_000, 0));
    let error = store.remove_users_from_group(&older, "readers", vec!["member".to_string()]).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &IamError::NoSuchGroup), "a replicated removal still names the members it was asked for, so a missing group is a real absence: {error:#}");
}

#[tokio::test]
async fn setting_the_status_of_a_group_the_drive_refuses_to_write_reports_the_failure() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    store.add_users_to_group(&ctx, "readers", Vec::new()).await.unwrap();
    objects.fail_next_write(&get_group_info_path("readers"), StorageError::FaultyDisk);

    let error = store.set_group_status(&ctx, "readers", false).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
    assert_eq!(store.rlock().iam_groups_map["readers"].status, STATUS_ENABLED, "the cached group keeps the status it had");
}

#[tokio::test]
async fn a_group_description_that_must_read_an_uncached_group_reports_the_failed_read() {
    let (storage, _) = local_objects();
    let auth = storage.auth;
    let drive = Arc::new(SecondGroupReadFails { inner: storage, group_reads: AtomicUsize::new(0) });
    let store = IAMStoreSys { auth, iam_storage_api: drive.clone(), write_mu: Default::default(), group: None, policy: None };
    let ctx = Ctx::background();
    store.add_users_to_group(&ctx, "readers", Vec::new()).await.unwrap();
    store.set_policy(&ctx, "audit", audit_policy()).await.unwrap();
    store.policy_db_set(&ctx, MappedPolicyKey { name: "readers", user_type: REG_USER, is_group: true }, "audit").await.unwrap();
    store.lock().await.iam_groups_map.remove("readers");
    drive.group_reads.store(0, Ordering::Relaxed);

    let error = store.get_group_description("readers").await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "the mapping was found, so the group record is required and its failure is not an absence: {error:#}");
}

#[tokio::test]
async fn listing_groups_reports_a_listing_that_failed() {
    let (storage, objects) = local_objects();
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    objects.fail_next_walk(StorageError::FaultyDisk);

    let error = store.list_groups(&ctx).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
}
