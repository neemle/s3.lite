//! Narrow ports of the remote bucket target registry (DOS-102): what the bucket API, site replication and the replication workers ask of it.
#![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use crate::admin_types;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::Arc;

/// Which remote targets a bucket has and how to reach them.
pub trait RemoteTargetCatalog: Send + Sync {
    fn list_targets(&self, ctx: &Ctx, bucket: &str, arn_type: &str) -> Vec<admin_types::BucketTarget>;
    fn list_bucket_targets(&self, _ctx: &Ctx, bucket: &str) -> Result<admin_types::BucketTargets>;
    fn get_remote_bucket_target_by_arn(&self, _ctx: &Ctx, bucket: &str, arn: &str) -> admin_types::BucketTarget;
    fn get_remote_target_client(&self, bucket: &str, arn: &str) -> Option<Arc<TargetClient>>;
    fn get_remote_arn(&self, bucket: &str, target: Option<&admin_types::BucketTarget>, depl_id: &str) -> (String, bool);
}

/// Adding, replacing and removing the remote targets of a bucket (and following the bucket metadata).
#[async_trait::async_trait]
pub trait RemoteTargetAdministration: Send + Sync {
    async fn set_target(&self, ctx: &Ctx, bucket: &str, target: &admin_types::BucketTarget, update: bool) -> Result<()>;
    async fn remove_target(&self, ctx: &Ctx, bucket: &str, arn_str: &str) -> Result<()>;
    fn update_all_targets(&self, bucket: &str, tgts: Option<&admin_types::BucketTargets>);
    fn set(&self, bucket: &str, metadata: &BucketMetadata);
    fn delete(&self, bucket: &str);
}

/// Is the remote endpoint reachable; remember that it was not.
pub trait RemoteTargetHealth: Send + Sync {
    fn mark_offline(&self, endpoint: &url::Url);
    fn health_stats(&self) -> HashMap<String, EpHealth>;
}

/// The target ARN of a peer site for a bucket.
pub trait SitePeerTargetArns: Send + Sync {
    fn get_remote_arn_for_peer(&self, bucket: &str, peer: &admin_types::PeerInfo) -> String;
}

/// The registry lock the callers hold across a read-modify-write of the targets.
pub trait RemoteTargetLocks: Send + Sync {
    fn r_lock(&self) -> parking_lot::RwLockReadGuard<'_, ()>;
    fn lock_exclusive(&self) -> parking_lot::RwLockWriteGuard<'_, ()>;
}

/// Everything the hub offers, as the one object the process state holds; consumers upcast it to the narrow trait they need.
pub trait BucketTargetsHandle: RemoteTargetCatalog + RemoteTargetAdministration + RemoteTargetHealth + SitePeerTargetArns + RemoteTargetLocks + Send + Sync {}

impl<T: RemoteTargetCatalog + RemoteTargetAdministration + RemoteTargetHealth + SitePeerTargetArns + RemoteTargetLocks + Send + Sync> BucketTargetsHandle for T {}
