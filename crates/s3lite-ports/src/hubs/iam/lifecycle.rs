//! Start-up of the IAM system.
#![warn(unused_must_use)]
use crate::ports::object::ObjectLayer;
use s3lite_ctx::Ctx;
use s3lite_etcd::EtcdClient;
use std::sync::Arc;
use std::time::Duration;

#[async_trait::async_trait]
pub trait IamLifecycle: Send + Sync {
    /// Has the store been attached and the first load run.
    fn initialized(&self) -> bool;
    /// May a missing identity or policy be taken as a revocation decision (the store is attached and the first load ran).
    fn ready_for_decisions(&self) -> bool;
    /// Attach the store (objects or etcd), load it once and start the watcher and the periodic refresh.
    async fn initialize(self: Arc<Self>, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>, etcd_client: Option<Arc<EtcdClient>>, iam_refresh_interval: Duration);
}
