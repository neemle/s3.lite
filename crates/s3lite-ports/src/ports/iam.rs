//! IAM storage port. Replaces Go `IAMStorageAPI` and `iamStorageWatcher` (cmd/iam-store.go).
pub use s3lite_types::reloc::iam::IamStorageWatcher;
use crate::cmd::iam_cache::IamCache;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ctx::Ctx;
use s3lite_etcd::cmd::Options;
use s3lite_types::reloc::iam::{
    IamRevisionIndex, IamWatchEvent, GroupInfo, IAMUserType, MappedPolicyMap, PolicyDoc, UserIdentity, UsersSysType,
};
use std::any::Any;

// MappedPolicyKey names a mapped policy entry: the user or group `name` of the given identity type.
#[derive(Clone, Copy, Debug)]
pub struct MappedPolicyKey<'a> {
    pub name: &'a str,
    pub user_type: IAMUserType,
    pub is_group: bool,
}

// IAMStorageAPI defines an interface for the IAM persistence layer
#[async_trait::async_trait]
pub trait IAMStorageAPI: Send + Sync {
    // TODO(port): Go type switches on the concrete store (*IAMObjectStore / *IAMEtcdStore)
    fn as_any(&self) -> &dyn Any;

    // The role of the read-write lock is to prevent go routines from
    // concurrently reading and writing the IAM storage. Go's lock()/rlock()
    // hand out the iamCache while the lock is held; here the lock owns the
    // cache and the IAM store::lock()/rlock() return guards that release it on
    // drop. The cache can be written to only through the write guard.
    fn cache_lock(&self) -> &Arc<parking_lot::RwLock<IamCache>>;
    fn get_users_sys_type(&self) -> UsersSysType;
    async fn load_policy_doc(&self, ctx: &Ctx, policy: &str, map: &mut HashMap<String, PolicyDoc>) -> Result<()>;
    async fn load_policy_doc_with_retry(
        &self,
        ctx: &Ctx,
        policy: &str,
        map: &mut HashMap<String, PolicyDoc>,
        retries: i64,
    ) -> Result<()>;
    async fn load_policy_docs(&self, ctx: &Ctx, map: &mut HashMap<String, PolicyDoc>) -> Result<()>;
    async fn load_user(
        &self,
        ctx: &Ctx,
        user: &str,
        user_type: IAMUserType,
        map: &mut HashMap<String, UserIdentity>,
    ) -> Result<()>;
    async fn load_secret_key(&self, ctx: &Ctx, user: &str, user_type: IAMUserType) -> Result<String>;
    async fn load_users(
        &self,
        ctx: &Ctx,
        user_type: IAMUserType,
        map: &mut HashMap<String, UserIdentity>,
    ) -> Result<()>;
    async fn load_group(&self, ctx: &Ctx, group: &str, map: &mut HashMap<String, GroupInfo>) -> Result<()>;
    async fn load_groups(&self, ctx: &Ctx, map: &mut HashMap<String, GroupInfo>) -> Result<()>;
    async fn load_mapped_policy(
        &self,
        ctx: &Ctx,
        key: MappedPolicyKey<'_>,
        mapping: &MappedPolicyMap,
    ) -> Result<()>;
    async fn load_mapped_policy_with_retry(
        &self,
        ctx: &Ctx,
        key: MappedPolicyKey<'_>,
        mapping: &MappedPolicyMap,
        retries: i64,
    ) -> Result<()>;
    async fn load_mapped_policies(
        &self,
        ctx: &Ctx,
        user_type: IAMUserType,
        is_group: bool,
        mapping: &MappedPolicyMap,
    ) -> Result<()>;
    async fn save_iam_config(
        &self,
        ctx: &Ctx,
        item: &(dyn Any + Send + Sync),
        path: &str,
        opts: Vec<Options>,
    ) -> Result<()>;
    async fn load_iam_config(&self, ctx: &Ctx, item: &mut (dyn Any + Send + Sync), path: &str) -> Result<()>;
    async fn delete_iam_config(&self, ctx: &Ctx, path: &str) -> Result<()>;
    fn revision_index(&self) -> Arc<IamRevisionIndex>;
    // as_watcher stands in for Go's `.(iamStorageWatcher)` type assertion (only the etcd store watches).
    fn as_watcher(self: Arc<Self>) -> Option<Arc<dyn IamConfigWatcher>> {
        None
    }
}

// IamConfigWatcher is the watching half of an IAM store (Go `iamStorageWatcher`): it streams the changes of the IAM
// config under `keyPath` until `ctx` ends. It takes the store by `Arc` because the watch spawns a task that outlives the
// call; only the etcd store implements it.
pub trait IamConfigWatcher: Send + Sync {
    fn watch(self: Arc<Self>, ctx: &Ctx, key_path: &str) -> tokio::sync::mpsc::Receiver<IamWatchEvent>;
}
