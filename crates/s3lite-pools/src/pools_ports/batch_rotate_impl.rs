//! The batch key rotation port on `ErasureServerPools`: the copies of a version in every pool, and the rewrite in one pool.
#![warn(unused_must_use)]
use anyhow::Result;
use async_trait::async_trait;
use crate::erasure_server_pool::ErasureServerPools;
use s3lite_batch::batch_rotate::{batch_authoritative_read, batch_authoritative_version, batch_rotate_read};
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_kernel::domain::kernel::objnames::encode_dir_object;
use s3lite_ports::cmd::object_api_interface::{GetObjectInfoFn, ObjectOptions};
use s3lite_ports::ports::locking::{NetLocker, RWLocker};
use s3lite_ports::ports::object::{CopySpec, ObjectLayer, ObjectRef};
use s3lite_service_core::cmd::{ObjectIO, check_get_obj_args};
use s3lite_service_core::cmd::hub_ports::{BatchRotatePools, PoolInventory};
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::readers::GetObjectReader;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_ctx::Ctx;

#[async_trait::async_trait]
impl BatchRotatePools for ErasureServerPools {
    async fn batch_authoritative_version(&self, ctx: &Ctx, bucket: &str, object: &str, version: ObjectInfo) -> Result<ObjectInfo> {
        if self.single_pool() {
            return Ok(version);
        }
        let version_id = if version.version_id.is_empty() { NULL_VERSION_ID.to_string() } else { version.version_id.clone() };
        self.replica_object_info(ctx, bucket, &encode_dir_object(object), ObjectOptions { version_id, no_lock: true, no_audit_log: true, ..Default::default() }).await
    }

    async fn batch_authoritative_read(&self, ctx: &Ctx, bucket: &str, object: &str, version: ObjectInfo) -> Result<ObjectInfo> {
        if self.single_pool() {
            return Ok(version);
        }
        let lock = self.new_ns_lock(bucket, &encode_dir_object(object));
        let lock_ctx = lock.get_r_lock(ctx, &self.deps.infra.operation_timeout).await?;
        let authoritative = BatchRotatePools::batch_authoritative_version(self, &lock_ctx.context(), bucket, object, version).await;
        lock.r_unlock(lock_ctx);
        authoritative
    }

    async fn batch_rotate_read(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<Option<(ObjectInfo, i64)>> {
        if self.single_pool() {
            return Ok(None);
        }
        check_get_obj_args(ctx, self.sys(), bucket, object)?;
        let (info, index, error) = self.get_latest_object_info_with_idx(ctx, bucket, object, options).await;
        if let Some(error) = error {
            return Err(error);
        }
        Ok(Some((info, index as i64)))
    }

    async fn open_pool_source(&self, pool: usize, bucket: &str, object: &str, options: ObjectOptions) -> Result<GetObjectReader> {
        self.server_pools[pool].get_object_n_info(ObjectRef::new(bucket, object), None, &::http::HeaderMap::default(), options).await
    }

    fn pool_is_moving(&self, pool: usize) -> bool {
        self.is_suspended(pool) || self.is_pool_rebalancing(pool)
    }

    async fn copy_in_pool(&self, pool: usize, bucket: &str, object: &str, src_info: ObjectInfo, src_opts: ObjectOptions, dst_opts: ObjectOptions) -> Result<()> {
        // method value z.replicaObjectInfo as a func field
        let pools_handle = self.arc();
        let replica_fn: GetObjectInfoFn = Arc::new(move |ctx: Ctx, bucket: String, object: String, options: ObjectOptions| -> futures::future::BoxFuture<'static, Result<ObjectInfo>> {
            let pools_handle = pools_handle.clone();
            Box::pin(async move { pools_handle.replica_object_info(&ctx, &bucket, &object, options).await })
        });
        let mut destination = dst_opts;
        destination.replica_object_info = Some(replica_fn);
        self.server_pools[pool].copy_object(CopySpec { src_bucket: bucket, src_object: object, dst_bucket: bucket, dst_object: object, src_info, src_opts, dst_opts: destination }).await?;
        Ok(())
    }
}
