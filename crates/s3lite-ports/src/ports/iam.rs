//! IAM storage port. Replaces Go `IAMStorageAPI` and `iamStorageWatcher` (cmd/iam-store.go).
pub use s3lite_types::reloc::iam::iamStorageWatcher;
use crate::cmd::iam_cache::iamCache;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::vendor::xsync;
use s3lite_etcd::cmd::options;
use s3lite_types::reloc::iam::{
    iamRevisionIndex, iamWatchEvent, GroupInfo, IAMUserType, MappedPolicy, PolicyDoc, UserIdentity, UsersSysType,
};
use std::any::Any;

// MappedPolicyKey names a mapped policy entry: the user or group `name` of the given identity type.
#[derive(Clone, Copy, Debug)]
pub struct MappedPolicyKey<'a> {
    pub name: &'a str,
    pub userType: IAMUserType,
    pub isGroup: bool,
}

// IAMStorageAPI defines an interface for the IAM persistence layer
#[async_trait::async_trait]
pub trait IAMStorageAPI: Send + Sync {
    // TODO(port): Go type switches on the concrete store (*IAMObjectStore / *IAMEtcdStore)
    fn as_any(&self) -> &dyn Any;

    // The role of the read-write lock is to prevent go routines from
    // concurrently reading and writing the IAM storage. Go's lock()/rlock()
    // hand out the iamCache while the lock is held; here the lock owns the
    // cache and IAMStoreSys::lock()/rlock() return guards that release it on
    // drop. The cache can be written to only through the write guard.
    fn cacheLock(&self) -> &Arc<parking_lot::RwLock<iamCache>>;
    fn getUsersSysType(&self) -> UsersSysType;
    async fn loadPolicyDoc(&self, ctx: &Ctx, policy: &str, m: &mut HashMap<String, PolicyDoc>) -> Result<()>;
    async fn loadPolicyDocWithRetry(
        &self,
        ctx: &Ctx,
        policy: &str,
        m: &mut HashMap<String, PolicyDoc>,
        retries: i64,
    ) -> Result<()>;
    async fn loadPolicyDocs(&self, ctx: &Ctx, m: &mut HashMap<String, PolicyDoc>) -> Result<()>;
    async fn loadUser(
        &self,
        ctx: &Ctx,
        user: &str,
        userType: IAMUserType,
        m: &mut HashMap<String, UserIdentity>,
    ) -> Result<()>;
    async fn loadSecretKey(&self, ctx: &Ctx, user: &str, userType: IAMUserType) -> Result<String>;
    async fn loadUsers(
        &self,
        ctx: &Ctx,
        userType: IAMUserType,
        m: &mut HashMap<String, UserIdentity>,
    ) -> Result<()>;
    async fn loadGroup(&self, ctx: &Ctx, group: &str, m: &mut HashMap<String, GroupInfo>) -> Result<()>;
    async fn loadGroups(&self, ctx: &Ctx, m: &mut HashMap<String, GroupInfo>) -> Result<()>;
    async fn loadMappedPolicy(
        &self,
        ctx: &Ctx,
        key: MappedPolicyKey<'_>,
        m: &xsync::MapOf<String, MappedPolicy>,
    ) -> Result<()>;
    async fn loadMappedPolicyWithRetry(
        &self,
        ctx: &Ctx,
        key: MappedPolicyKey<'_>,
        m: &xsync::MapOf<String, MappedPolicy>,
        retries: i64,
    ) -> Result<()>;
    async fn loadMappedPolicies(
        &self,
        ctx: &Ctx,
        userType: IAMUserType,
        isGroup: bool,
        m: &xsync::MapOf<String, MappedPolicy>,
    ) -> Result<()>;
    async fn saveIAMConfig(
        &self,
        ctx: &Ctx,
        item: &(dyn Any + Send + Sync),
        path: &str,
        opts: Vec<options>,
    ) -> Result<()>;
    async fn loadIAMConfig(&self, ctx: &Ctx, item: &mut (dyn Any + Send + Sync), path: &str) -> Result<()>;
    async fn deleteIAMConfig(&self, ctx: &Ctx, path: &str) -> Result<()>;
    async fn listIAMConfigPaths(&self, ctx: &Ctx) -> Result<Vec<String>>;
    fn revisionIndex(&self) -> Arc<iamRevisionIndex>;
    // as_watcher stands in for Go's `.(iamStorageWatcher)` type assertion (only the etcd store watches).
    fn as_watcher(self: Arc<Self>) -> Option<Arc<dyn IamConfigWatcher>> {
        None
    }
}

// IamConfigWatcher is the watching half of an IAM store (Go `iamStorageWatcher`): it streams the changes of the IAM
// config under `keyPath` until `ctx` ends. It takes the store by `Arc` because the watch spawns a task that outlives the
// call; only the etcd store implements it.
pub trait IamConfigWatcher: Send + Sync {
    fn watch(self: Arc<Self>, ctx: &Ctx, keyPath: &str) -> tokio::sync::mpsc::Receiver<iamWatchEvent>;
}
