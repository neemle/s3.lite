//! IAM storage port. Replaces Go `IAMStorageAPI` and `iamStorageWatcher` (cmd/iam-store.go).
pub use crate::cmd::iamStorageWatcher;
use crate::cmd::*;
use crate::internal::auth;
use crate::madmin;
use crate::pkg::policy;
use crate::prelude::*;
use crate::vendor::context::{self, Context};
use crate::vendor::xsync;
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
    async fn loadPolicyDoc(&self, ctx: &Context, policy: &str, m: &mut HashMap<String, PolicyDoc>) -> Result<()>;
    async fn loadPolicyDocWithRetry(
        &self,
        ctx: &Context,
        policy: &str,
        m: &mut HashMap<String, PolicyDoc>,
        retries: i64,
    ) -> Result<()>;
    async fn loadPolicyDocs(&self, ctx: &Context, m: &mut HashMap<String, PolicyDoc>) -> Result<()>;
    async fn loadUser(
        &self,
        ctx: &Context,
        user: &str,
        userType: IAMUserType,
        m: &mut HashMap<String, UserIdentity>,
    ) -> Result<()>;
    async fn loadSecretKey(&self, ctx: &Context, user: &str, userType: IAMUserType) -> Result<String>;
    async fn loadUsers(
        &self,
        ctx: &Context,
        userType: IAMUserType,
        m: &mut HashMap<String, UserIdentity>,
    ) -> Result<()>;
    async fn loadGroup(&self, ctx: &Context, group: &str, m: &mut HashMap<String, GroupInfo>) -> Result<()>;
    async fn loadGroups(&self, ctx: &Context, m: &mut HashMap<String, GroupInfo>) -> Result<()>;
    async fn loadMappedPolicy(
        &self,
        ctx: &Context,
        key: MappedPolicyKey<'_>,
        m: &xsync::MapOf<String, MappedPolicy>,
    ) -> Result<()>;
    async fn loadMappedPolicyWithRetry(
        &self,
        ctx: &Context,
        key: MappedPolicyKey<'_>,
        m: &xsync::MapOf<String, MappedPolicy>,
        retries: i64,
    ) -> Result<()>;
    async fn loadMappedPolicies(
        &self,
        ctx: &Context,
        userType: IAMUserType,
        isGroup: bool,
        m: &xsync::MapOf<String, MappedPolicy>,
    ) -> Result<()>;
    async fn saveIAMConfig(
        &self,
        ctx: &Context,
        item: &(dyn Any + Send + Sync),
        path: &str,
        opts: Vec<options>,
    ) -> Result<()>;
    async fn loadIAMConfig(&self, ctx: &Context, item: &mut (dyn Any + Send + Sync), path: &str) -> Result<()>;
    async fn deleteIAMConfig(&self, ctx: &Context, path: &str) -> Result<()>;
    async fn listIAMConfigPaths(&self, ctx: &Context) -> Result<Vec<String>>;
    fn revisionIndex(&self) -> Arc<iamRevisionIndex>;
    // as_etcd_watcher stands in for Go's `.(iamStorageWatcher)` type assertion (only the etcd store watches).
    fn as_etcd_watcher(self: Arc<Self>) -> Option<Arc<IAMEtcdStore>> {
        None
    }
}
