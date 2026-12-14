use async_trait::async_trait;
use s3lite_etcd::cmd::Options;
use s3lite_ports::cmd::iam_cache::IamCache;
use s3lite_ports::ports::iam::{IAMStorageAPI, MappedPolicyKey};
use s3lite_types::reloc::iam::{
    GroupInfo, IAMUserType, IamRevisionIndex, MappedPolicyMap, PolicyDoc, UserIdentity, UsersSysType,
};
use s3lite_ctx::Ctx;
use s3lite_iam_store::IAMObjectStore;
use s3lite_types::cmd::StorageError;
use std::collections::HashMap;
use std::sync::Arc;
use anyhow::Result;
use std::any::Any;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

// A store that is neither the object nor the etcd backend: the revision protocol has no
// distributed lock to take for it. Counting the identity reads also lets the second read of
// a path - the one the write itself makes - fail while the read of the stored revision wins.
struct UnlockedStore {
    inner: IAMObjectStore,
    reads: AtomicUsize,
    fail_after_reads: usize,
}

#[async_trait::async_trait]
impl IAMStorageAPI for UnlockedStore {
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
        let seen = self.reads.fetch_add(1, Ordering::SeqCst) + 1;
        if seen > self.fail_after_reads {
            return Err(anyhow::Error::new(StorageError::FaultyDisk));
        }
        self.inner.load_iam_config(ctx, item, path).await
    }
    async fn delete_iam_config(&self, ctx: &Ctx, path: &str) -> Result<()> { self.inner.delete_iam_config(ctx, path).await }
    fn revision_index(&self) -> Arc<IamRevisionIndex> { self.inner.index.clone() }
}

mod record_tombstone_tests;
mod group_tombstone_tests;
