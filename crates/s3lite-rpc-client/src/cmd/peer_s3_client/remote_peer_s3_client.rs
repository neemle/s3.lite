use crate::env::RpcClientHost;
use s3lite_types::cmd::endpoint::Node;
use std::sync::Arc;
use crate::internal::grid;
use s3lite_ports::ports::cluster::PeerS3Client;
use crate::cmd::peer_rest_client::{
    DELETE_BUCKET_RPC, HEAD_BUCKET_RPC, HEAL_BUCKET_RPC, LIST_BUCKETS_RPC, MAKE_BUCKET_RPC,
};
use crate::cmd::storage_rest_client::to_storage_err;
use crate::logging::bug_log_if;
use s3lite_ports::cmd::object_api_interface::{DeleteBucketOptions, MakeBucketOptions};
use s3lite_rpc_proto::cmd::peer_s3_common::{
    PEER_S3_BUCKET, PEER_S3_BUCKET_DELETED, PEER_S3_BUCKET_DRY_RUN, PEER_S3_BUCKET_FORCE_CREATE,
    PEER_S3_BUCKET_FORCE_DELETE,
};
use s3lite_types::cmd::BucketInfo;
use s3lite_types::cmd::bucket_options::BucketOptions;
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;
use async_trait::async_trait;
use crate::admin_types;
use s3lite_ctx::Ctx;
use crate::cmd::peer_s3_client::heal_peer::heal_bucket_peer_mss;

// client to talk to peer Nodes.
pub struct RemotePeerS3Client {
    pub node: Node,
    pub pools: parking_lot::Mutex<Vec<i64>>,

    // Function that returns the grid connection for this peer when initialized.
    // Will return nil if the grid connection is not initialized yet.
    pub grid_conn: Box<dyn Fn() -> Option<Arc<grid::Connection>> + Send + Sync>,

    // What the client asks of its host process (drive timeout, grid).
    pub host: Arc<dyn RpcClientHost>,
}

impl RemotePeerS3Client {
pub async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        let client = self;
        let ctx = ctx.with_timeout(self.host.drive_max_timeout());

        let grid_conn = (client.grid_conn)();
        let bi = LIST_BUCKETS_RPC
            .call(
                grid::Ctx::from(ctx.to_token().clone()),
                grid_conn.as_deref().map(|connection| connection as &dyn grid::Requester),
                options,
            )
            .await;
        let mut bi = match bi {
            Err(error) => {
                ctx.cancel();
                return Err(to_storage_err(error));
            }
            Ok(bi) => bi,
        };
        let mut buckets: Vec<BucketInfo> = Vec::with_capacity(bi.value().len());
        for entry in bi.value().iter() {
            // Go: if b != nil
            buckets.push(entry.clone());
        }
        bi.recycle(); // BucketInfo has no internal pointers, so it's safe to recycle.
        ctx.cancel();
        Ok(buckets)
    }

pub async fn heal_bucket(&self, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        let client = self;
        let connection = (client.grid_conn)();
        if connection.is_none() {
            return Ok(admin_types::HealResultItem::default());
        }

        let mss = heal_bucket_peer_mss(bucket, &options);

        let ctx = ctx.with_timeout(self.host.drive_max_timeout());

        let response = HEAL_BUCKET_RPC
            .call(
                grid::Ctx::from(ctx.to_token().clone()),
                connection.as_deref().map(|connection| connection as &dyn grid::Requester),
                mss,
            )
            .await;
        ctx.cancel();
        match response {
            Ok(response) => Ok(response.value_or_zero()),
            Err(error) => Err(to_storage_err(error)),
        }
    }

// GetBucketInfo returns bucket stat info from a peer
    pub(crate) async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        let client = self;
        let connection = (client.grid_conn)();
        if connection.is_none() {
            return Ok(BucketInfo::default());
        }

        let mss = grid::new_mss_with(HashMap::from([
            (PEER_S3_BUCKET.to_string(), bucket.to_string()),
            (PEER_S3_BUCKET_DELETED.to_string(), options.deleted.to_string()),
        ]));

        let ctx = ctx.with_timeout(self.host.drive_max_timeout());

        let vol_info = HEAD_BUCKET_RPC
            .call(
                grid::Ctx::from(ctx.to_token().clone()),
                connection.as_deref().map(|connection| connection as &dyn grid::Requester),
                mss,
            )
            .await;
        ctx.cancel();
        let vol_info = match vol_info {
            Err(error) => return Err(to_storage_err(error)),
            Ok(value) => value,
        };

        Ok(BucketInfo {
            name: vol_info.name.clone(),
            created: vol_info.created,
            deleted: vol_info.deleted,
            ..Default::default()
        })
    }

// MakeBucket creates a bucket on a peer
    pub async fn make_bucket(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        let client = self;
        let connection = (client.grid_conn)();
        if connection.is_none() {
            return Ok(());
        }

        let mss = grid::new_mss_with(HashMap::from([
            (PEER_S3_BUCKET.to_string(), bucket.to_string()),
            (PEER_S3_BUCKET_FORCE_CREATE.to_string(), options.force_create.to_string()),
        ]));

        let ctx = ctx.with_timeout(self.host.drive_max_timeout());

        let result = MAKE_BUCKET_RPC
            .call(
                grid::Ctx::from(ctx.to_token().clone()),
                connection.as_deref().map(|connection| connection as &dyn grid::Requester),
                mss,
            )
            .await;
        ctx.cancel();
        match result {
            Ok(_) => Ok(()),
            Err(error) => Err(to_storage_err(error)),
        }
    }

// DeleteBucket deletes bucket on a peer
    pub async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        let client = self;
        let connection = (client.grid_conn)();
        if connection.is_none() {
            return Ok(());
        }

        let mss = grid::new_mss_with(HashMap::from([
            (PEER_S3_BUCKET.to_string(), bucket.to_string()),
            (PEER_S3_BUCKET_FORCE_DELETE.to_string(), options.force.to_string()),
        ]));

        let ctx = ctx.with_timeout(self.host.drive_max_timeout());

        let result = DELETE_BUCKET_RPC
            .call(
                grid::Ctx::from(ctx.to_token().clone()),
                connection.as_deref().map(|connection| connection as &dyn grid::Requester),
                mss,
            )
            .await;
        ctx.cancel();
        match result {
            Ok(_) => Ok(()),
            Err(error) => Err(to_storage_err(error)),
        }
    }

pub(crate) fn get_host(&self) -> String {
        let client = self;
        client.node.host.clone()
    }

pub(crate) fn get_pools(&self) -> Vec<i64> {
        let client = self;
        client.pools.lock().clone()
    }

pub(crate) fn set_pools(&self, pool_ids: Vec<i64>) {
        let client = self;
        let mut pools = vec![0i64; pool_ids.len()];
        pools.copy_from_slice(&pool_ids);
        *client.pools.lock() = pools;
    }
}

#[async_trait]
impl PeerS3Client for RemotePeerS3Client {
    async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        RemotePeerS3Client::list_buckets(self, ctx, options).await
    }
    async fn heal_bucket(&self, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        RemotePeerS3Client::heal_bucket(self, ctx, bucket, options).await
    }
    async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        RemotePeerS3Client::get_bucket_info(self, ctx, bucket, options).await
    }
    async fn make_bucket(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        RemotePeerS3Client::make_bucket(self, ctx, bucket, options).await
    }
    async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        RemotePeerS3Client::delete_bucket(self, ctx, bucket, options).await
    }
    fn get_host(&self) -> String {
        RemotePeerS3Client::get_host(self)
    }
    fn set_pools(&self, pools: Vec<i64>) {
        RemotePeerS3Client::set_pools(self, pools)
    }
    fn get_pools(&self) -> Vec<i64> {
        RemotePeerS3Client::get_pools(self)
    }
}
