//! Tier ownership and pool maintenance: the narrow ports forward to the inherent methods of `ErasureServerPools`.
#![warn(unused_must_use)]
use anyhow::Result;
use async_trait::async_trait;
use crate::erasure_purge_records::sweep_purged_markers;
use crate::erasure_server_pool::ErasureServerPools;
use crate::prefix_usage::load_prefix_usage_of_pools;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::cmd::object_api_interface::DeleteBucketOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::hub_ports::{PoolsMaintenance, TierRemoteOwnership};
use s3lite_service_core::cmd::pools_types::TierRemoteTuple;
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
impl TierRemoteOwnership for ErasureServerPools {
    async fn delete_tier_tuple(&self, ctx: &Ctx, bucket: &str, object: &str, tuple: TierRemoteTuple) -> Result<()> {
        ErasureServerPools::delete_tier_tuple(self, ctx, bucket, object, tuple).await
    }
}

#[async_trait::async_trait]
impl PoolsMaintenance for ErasureServerPools {
    async fn delete_all(&self, ctx: &Ctx, bucket: &str, prefix: &str) {
        ErasureServerPools::delete_all(self, ctx, bucket, prefix).await
    }
    async fn sweep_purged_markers(&self, ctx: &Ctx) {
        sweep_purged_markers(ctx, self).await
    }
    async fn delete_bucket_on_peers(&self, path: &str) {
        let _ = self.s3_peer.delete_bucket(&GLOBAL_CONTEXT, path, DeleteBucketOptions::default()).await;
    }
    async fn load_prefix_usage(&self, ctx: &tokio_util::sync::CancellationToken, bucket: &str) -> Result<std::collections::HashMap<String, u64>> {
        load_prefix_usage_of_pools(self, ctx, bucket).await
    }
}
