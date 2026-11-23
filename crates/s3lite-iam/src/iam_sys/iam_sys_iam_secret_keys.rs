use crate::*;
use crate::prelude::*;
use std::sync::atomic::Ordering;
use s3lite_types::reloc::iam::{
    IAMUserType, SVC_USER,
};
use crate::pkg::policy;
use s3lite_ctx::Ctx;
use crate::iam_sys::iam_sys::IAMSys;

#[async_trait::async_trait]
impl IamSecretKeys for IAMSys {
    async fn load_secret_key(&self, ctx: &Ctx, user: &str, user_type: IAMUserType) -> Result<String> {
        IAMSys::store(self).load_secret_key(ctx, user, user_type).await
    }
}

impl IamRevocationRecords for IAMSys {
    fn revocation_record_count(&self) -> Option<usize> {
        self.store.read().as_ref().map(|store| store.revision_index().count())
    }
}

impl IamRefreshStatistics for IAMSys {
    fn last_refresh_time_unix_nano(&self) -> u64 {
        self.last_refresh_time_unix_nano.load(Ordering::SeqCst)
    }
    fn last_refresh_duration_milliseconds(&self) -> u64 {
        self.last_refresh_duration_milliseconds.load(Ordering::SeqCst)
    }
    fn total_refresh_successes(&self) -> u64 {
        self.total_refresh_successes.load(Ordering::SeqCst)
    }
    fn total_refresh_failures(&self) -> u64 {
        self.total_refresh_failures.load(Ordering::SeqCst)
    }
}

#[async_trait::async_trait]
impl IamRevisionProtocol for IAMSys {
    async fn peer_iam_revisions(&self, app: &'static AppState, ctx: &Ctx, batch_json: &[u8]) -> Result<s3lite_sitepb::pb::IamRevisionsReply> {
        peer_iam_revisions_of(app, ctx, batch_json).await
    }
}

#[async_trait::async_trait]
impl IamBatchPolicies for IAMSys {
    async fn batch_snapshot(&self, ctx: &Ctx) -> Box<dyn BatchPolicySnapshotHandle> {
        Box::new(IAMSys::store(self).batch_snapshot(ctx).await)
    }

    async fn batch_local_policies(
        &self,
        principal: &BatchJobPrincipal,
        args: &policy::Args,
        with_mapped: bool,
        snapshot: Option<&dyn BatchPolicySnapshotHandle>,
    ) -> Result<(Option<policy::Policy>, Option<policy::Policy>)> {
        let snapshot = snapshot.map(|handle| handle.as_any().downcast_ref::<BatchPolicySnapshot>().expect("the snapshot of the IAM service"));
        IAMSys::batch_local_policies(self, principal, args, with_mapped, snapshot).await
    }
}

impl IAMSys {
    // sync.Mutex
    pub fn lock_exclusive(&self) -> parking_lot::MutexGuard<'_, ()> {
        self.mutex.lock()
    }

    // initStore precedes the first successful cache load. During that interval a missing identity or policy is not a
    // revocation decision, including for root: true once the store is attached and the first load ran.
    pub fn ready_for_decisions(&self) -> bool {
        let _guard = self.lock_exclusive();
        if self.store.read().is_none() {
            return false;
        }
        self.config_loaded.is_cancelled()
    }

    // sys.store (non-nil once initStore ran)
    pub fn store(&self) -> Arc<IAMStoreSys> {
        self.store.read().clone().unwrap()
    }
}

impl IAMSys {
    // The store once IAM is initialized, else the error the peer notification handlers answer with.
    pub fn initialized_store(&self) -> Result<Arc<IAMStoreSys>> {
        if !self.initialized() {
            return Err(PeerError::ServerNotInitialized.into());
        }
        Ok(self.store())
    }

    // LoadGroup - loads a specific group from storage, and updates the
    // memberships cache. If the specified group does not exist in
    // storage, it is removed from in-memory maps as well - this
    // simplifies the implementation for group removal. This is called
    // only via IAM notifications.
    pub async fn load_group(&self, ctx: &Ctx, group: &str) -> Result<()> {
        self.initialized_store()?.group_notification_handler(ctx, group).await
    }

    // LoadPolicy - reloads a specific canned policy from backend disks or etcd.
    pub async fn load_policy(&self, ctx: &Ctx, policy_name: &str) -> Result<()> {
        self.initialized_store()?.policy_notification_handler(ctx, policy_name).await
    }

    // LoadPolicyMapping - loads the mapped policy for a user or group
    // from storage into server memory.
    pub async fn load_policy_mapping(&self, ctx: &Ctx, user_or_group: &str, user_type: IAMUserType, is_group: bool) -> Result<()> {
        self.initialized_store()?.policy_mapping_notification_handler(ctx, user_or_group, is_group, user_type).await
    }

    // LoadUser - reloads a specific user from backend disks or etcd.
    pub async fn load_user_by_access_key(&self, ctx: &Ctx, access_key: &str, user_type: IAMUserType) -> Result<()> {
        self.initialized_store()?.user_notification_handler(ctx, access_key, user_type).await
    }

    // LoadUserAfterDelete reloads a parent's identity and cached dependents after a
    // sibling committed a deletion. Each record may already have been recreated.
    pub async fn load_user_after_delete(&self, ctx: &Ctx, access_key: &str) -> Result<()> {
        self.initialized_store()?.user_deletion_notification_handler(ctx, access_key).await
    }

    // LoadServiceAccount - reloads a specific service account from backend disks or etcd.
    pub async fn load_service_account(&self, ctx: &Ctx, access_key: &str) -> Result<()> {
        self.initialized_store()?.user_notification_handler(ctx, access_key, SVC_USER).await
    }

    // initStore initializes IAM stores
}
