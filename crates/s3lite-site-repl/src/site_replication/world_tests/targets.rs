//! The remote bucket targets of the site as the registry keeps them, with every change recorded.
use crate::prelude::Result;
use crate::*;
use anyhow::anyhow;
use s3lite_ctx::Ctx;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::Mutex;

#[derive(Default)]
pub(crate) struct FakeTargets {
    /// The targets of each bucket; a bucket that never had one has no entry.
    pub(crate) targets: Mutex<HashMap<String, Vec<admin_types::BucketTarget>>>,
    /// The targets set (bucket, target, whether an existing one is replaced), in order.
    pub(crate) set_calls: Mutex<Vec<(String, admin_types::BucketTarget, bool)>>,
    /// What the validation of a destination answers (whether it is the server itself, the problem).
    pub(crate) validation: Mutex<Option<(bool, APIError)>>,
    pub(crate) offline: Mutex<HashSet<String>>,
    pub(crate) marked_offline: Mutex<Vec<String>>,
    /// The targets removed (bucket, ARN), in order.
    pub(crate) removed: Mutex<Vec<(String, String)>>,
    refusing_set: Mutex<bool>,
    refusing_remove: Mutex<bool>,
    lock: parking_lot::RwLock<()>,
}

s3lite_service_core::impl_hub_any!(FakeTargets);

impl FakeTargets {
    pub(crate) fn hold(&self, bucket: &str, target: admin_types::BucketTarget) {
        self.targets.lock().unwrap().entry(bucket.into()).or_default().push(target);
    }

    /// Setting a target fails from now on.
    pub(crate) fn refuse_set(&self) {
        *self.refusing_set.lock().unwrap() = true;
    }

    /// Removing a target fails from now on.
    pub(crate) fn refuse_remove(&self) {
        *self.refusing_remove.lock().unwrap() = true;
    }

    pub(crate) fn set_calls(&self) -> Vec<(String, admin_types::BucketTarget, bool)> {
        self.set_calls.lock().unwrap().clone()
    }
}

impl RemoteTargetCatalog for FakeTargets {
    fn list_targets(&self, _ctx: &Ctx, bucket: &str, _arn_type: &str) -> Vec<admin_types::BucketTarget> {
        let targets = self.targets.lock().unwrap();
        if bucket.is_empty() {
            return targets.values().flatten().cloned().collect();
        }
        targets.get(bucket).cloned().unwrap_or_default()
    }

    fn list_bucket_targets(&self, _ctx: &Ctx, bucket: &str) -> Result<admin_types::BucketTargets> {
        match self.targets.lock().unwrap().get(bucket) {
            Some(targets) => Ok(admin_types::BucketTargets { targets: targets.clone() }),
            None => Err(anyhow!("the bucket {bucket} has no remote targets")),
        }
    }

    fn get_remote_bucket_target_by_arn(&self, _ctx: &Ctx, bucket: &str, arn: &str) -> admin_types::BucketTarget {
        self.targets.lock().unwrap().get(bucket).and_then(|targets| targets.iter().find(|target| target.arn == arn).cloned()).unwrap_or_default()
    }

    fn get_remote_target_client(&self, _bucket: &str, _arn: &str) -> Option<Arc<TargetClient>> {
        panic!("unexpected bucket targets call: get_remote_target_client")
    }

    fn get_remote_arn(&self, bucket: &str, target: Option<&admin_types::BucketTarget>, depl_id: &str) -> (String, bool) {
        let existing = self.targets.lock().unwrap().get(bucket).and_then(|targets| targets.iter().find(|held| target.is_some_and(|wanted| held.endpoint == wanted.endpoint && held.deployment_id == wanted.deployment_id)).map(|held| held.arn.clone()));
        match existing {
            Some(arn) => (arn, true),
            None => (format!("arn:s3lite:replication::{depl_id}:{bucket}"), false),
        }
    }
}

#[async_trait::async_trait]
impl RemoteTargetAdministration for FakeTargets {
    async fn set_target(&self, _ctx: &Ctx, bucket: &str, target: &admin_types::BucketTarget, update: bool) -> Result<()> {
        if *self.refusing_set.lock().unwrap() {
            return Err(anyhow!("the target {} is refused", target.arn));
        }
        self.set_calls.lock().unwrap().push((bucket.into(), target.clone(), update));
        let mut targets = self.targets.lock().unwrap();
        let held = targets.entry(bucket.into()).or_default();
        match held.iter_mut().find(|held| held.arn == target.arn) {
            Some(slot) => *slot = target.clone(),
            None => held.push(target.clone()),
        }
        Ok(())
    }

    async fn remove_target(&self, _ctx: &Ctx, bucket: &str, arn_str: &str) -> Result<()> {
        if *self.refusing_remove.lock().unwrap() {
            return Err(anyhow!("removing the target {arn_str} is refused"));
        }
        let mut targets = self.targets.lock().unwrap();
        let Some(held) = targets.get_mut(bucket).filter(|held| held.iter().any(|target| target.arn == arn_str)) else {
            return Err(BucketRemoteTargetNotFound { bucket: bucket.into(), ..Default::default() }.into());
        };
        held.retain(|target| target.arn != arn_str);
        self.removed.lock().unwrap().push((bucket.into(), arn_str.into()));
        Ok(())
    }

    fn update_all_targets(&self, _bucket: &str, _tgts: Option<&admin_types::BucketTargets>) {
        panic!("unexpected bucket targets call: update_all_targets")
    }

    fn set(&self, _bucket: &str, _metadata: &BucketMetadata) {
        panic!("unexpected bucket targets call: set")
    }

    fn delete(&self, _bucket: &str) {
        panic!("unexpected bucket targets call: delete")
    }
}

impl RemoteTargetHealth for FakeTargets {
    fn is_offline(&self, endpoint: &url::Url) -> bool {
        self.offline.lock().unwrap().contains(endpoint.as_str())
    }

    fn mark_offline(&self, endpoint: &url::Url) {
        self.marked_offline.lock().unwrap().push(endpoint.to_string());
        self.offline.lock().unwrap().insert(endpoint.to_string());
    }

    fn health_stats(&self) -> HashMap<String, EpHealth> {
        panic!("unexpected bucket targets call: health_stats")
    }
}

impl SitePeerTargetArns for FakeTargets {
    fn get_remote_arn_for_peer(&self, bucket: &str, peer: &admin_types::PeerInfo) -> String {
        let targets = self.targets.lock().unwrap();
        targets.get(bucket).and_then(|targets| targets.iter().find(|target| target.deployment_id == peer.deployment_id)).map(|target| target.arn.clone()).unwrap_or_default()
    }
}

impl RemoteTargetLocks for FakeTargets {
    fn r_lock(&self) -> parking_lot::RwLockReadGuard<'_, ()> {
        self.lock.read()
    }

    fn lock_exclusive(&self) -> parking_lot::RwLockWriteGuard<'_, ()> {
        self.lock.write()
    }
}

#[async_trait::async_trait]
impl RemoteTargetValidation for FakeTargets {
    async fn validate_replication_destination(&self, _ctx: &Ctx, _bucket: &str, _r_cfg: &crate::internal::bucket::replication::Config, _options: Option<&ValidateReplicationDestinationOptions>) -> (bool, APIError) {
        self.validation.lock().unwrap().clone().unwrap_or((false, NO_ERROR.clone()))
    }
}
