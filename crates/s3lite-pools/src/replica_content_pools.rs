use crate::erasure_server_pool::ErasureServerPools;
use s3lite_objects::replica_content::{IncomingReplica, lookup_options, verify_locked_replica};
use s3lite_ports::cmd::engine_vocab::{ReplicaContentGuardFn, ReplicaContentOpenFn};
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef};
use s3lite_service_core::cmd::ObjectIO;
use s3lite_types::cmd::{ObjectInfo, is_err_object_not_found, is_err_version_not_found};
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
use s3lite_service_core::prelude::Result;
use std::sync::Arc;
use s3lite_ctx::Ctx;

impl ErasureServerPools {
    /// The guard that options carry: refuses a replica that would replace the content of a protected version.
    pub fn replica_content_guard(&self) -> ReplicaContentGuardFn {
        let pools = self.arc();
        Arc::new(move |ctx: Ctx, bucket: String, object: String, info: ObjectInfo, open_content: ReplicaContentOpenFn| {
            let pools = pools.clone();
            Box::pin(async move { pools.guard_replica_content(&ctx, IncomingReplica { bucket, object, info, open_content }).await })
        })
    }

    pub async fn guard_replica_content(&self, ctx: &Ctx, incoming: IncomingReplica) -> Result<()> {
        let options = lookup_options(&incoming.info);
        let copies = match self.object_pool_infos(ctx, &incoming.bucket, &incoming.object, options.clone()).await {
            Ok(copies) => copies,
            Err(error) if is_err_object_not_found(&error) || is_err_version_not_found(&error) => return Ok(()),
            Err(error) => return Err(error),
        };
        for copy in copies.iter() {
            let open_stored = self.open_pool_replica(copy.index, &incoming, &options);
            verify_locked_replica(ctx, &incoming.info, &copy.obj_info, incoming.open_content.clone(), open_stored).await?;
        }
        Ok(())
    }

    fn open_pool_replica(&self, pool_index: usize, incoming: &IncomingReplica, options: &ObjectOptions) -> ReplicaContentOpenFn {
        let (pool, bucket, object, options) = (self.server_pools[pool_index].clone(), incoming.bucket.clone(), incoming.object.clone(), options.clone());
        Arc::new(move || {
            let (pool, bucket, object, options) = (pool.clone(), bucket.clone(), object.clone(), options.clone());
            Box::pin(async move { pool.get_object_n_info(ObjectRef::new(&bucket, &object), None, &::http::HeaderMap::default(), options).await })
        })
    }
}
