//! ConsoleBackend implemented over the object-layer port. The composition root injects how to
//! obtain the (late-initialised) object layer and the root credentials, so this adapter reads no globals.
use s3lite_ctx::Ctx;
use super::layer::Layer;
use crate::console::backend::*;
use crate::env::ConsoleEnv;
use crate::ports::object::ObjectLayer;
use crate::vendor::*;
use async_trait::async_trait;
use std::sync::Arc;

/// ObjectLayerFn returns the current object layer, or None while the server is still starting.
pub type ObjectLayerFn = Arc<dyn Fn() -> Option<Arc<dyn ObjectLayer>> + Send + Sync>;

/// CredsFn returns the root (access key, secret key) pair.
pub type CredsFn = Arc<dyn Fn() -> (String, String) + Send + Sync>;

pub struct ObjectLayerBackend {
    objects: ObjectLayerFn,
    creds: CredsFn,
    endpoint: String,
    ctx: Ctx,
    env: Arc<dyn ConsoleEnv>,
}

/// constant_time_eq compares secrets without an early exit.
fn constant_time_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = (a.len() ^ b.len()) as u8;
    for i in 0..a.len().max(b.len()) {
        diff |= a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0);
    }
    diff == 0
}

impl ObjectLayerBackend {
    pub fn new(objects: ObjectLayerFn, creds: CredsFn, endpoint: String, ctx: Ctx, env: Arc<dyn ConsoleEnv>) -> ObjectLayerBackend {
        ObjectLayerBackend { objects, creds, endpoint, ctx, env }
    }

    fn layer(&self) -> BackendResult<Layer> {
        match (self.objects)() {
            Some(obj) => Ok(Layer { obj, ctx: self.ctx.clone(), env: self.env.clone() }),
            None => Err(BackendError::new(503, "Server not initialized, please try again")),
        }
    }
}

#[async_trait]
impl ConsoleBackend for ObjectLayerBackend {
    fn authenticate(&self, access_key: &str, secret_key: &str) -> BackendResult<()> {
        let (ak, sk) = (self.creds)();
        let ok = constant_time_eq(access_key, &ak) & constant_time_eq(secret_key, &sk);
        if ok && !ak.is_empty() { Ok(()) } else { Err(BackendError::unauthorized("invalid Login")) }
    }

    fn endpoint(&self) -> String {
        self.endpoint.clone()
    }

    async fn list_buckets(&self) -> BackendResult<Vec<BucketEntry>> {
        self.layer()?.list_buckets().await
    }

    async fn bucket_info(&self, name: &str) -> BackendResult<BucketEntry> {
        self.layer()?.bucket_info(name).await
    }

    async fn make_bucket(&self, req: &MakeBucketReq) -> BackendResult<()> {
        self.layer()?.make_bucket(req).await
    }

    async fn delete_bucket(&self, name: &str) -> BackendResult<()> {
        self.layer()?.delete_bucket(name).await
    }

    async fn list_objects(&self, req: &ListReq) -> BackendResult<Vec<ObjectEntry>> {
        self.layer()?.list(req).await
    }

    async fn object_info(&self, bucket: &str, key: &str, version_id: &str) -> BackendResult<ObjectMeta> {
        self.layer()?.object_info(bucket, key, version_id).await
    }

    async fn get_object(&self, bucket: &str, key: &str, version_id: &str) -> BackendResult<ObjectData> {
        self.layer()?.get(bucket, key, version_id).await
    }

    async fn put_object(&self, req: PutReq) -> BackendResult<()> {
        self.layer()?.put(req).await
    }

    async fn delete_object(&self, req: &DeleteReq) -> BackendResult<()> {
        self.layer()?.delete(req).await
    }

    async fn admin_info(&self) -> BackendResult<AdminInfo> {
        self.layer()?.admin_info().await
    }
}
