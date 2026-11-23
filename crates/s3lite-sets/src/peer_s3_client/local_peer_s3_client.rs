use crate::prelude::*;
use crate::*;
use async_trait::async_trait;
use crate::admin_types;
use s3lite_ctx::Ctx;

pub struct LocalPeerS3Client {
    pub node: Node,
    pub pools: parking_lot::Mutex<Vec<i64>>,
    // the drives of this node, which the bucket operations of this side run on
    pub drives: Arc<LocalDrives>,
    // the system directory of the deployment
    pub sys: SysDirs,
}

impl LocalPeerS3Client {
pub fn get_host(&self) -> String {
        self.node.host.clone()
    }

pub fn set_pools(&self, pools: Vec<i64>) {
        *self.pools.lock() = pools;
    }

pub fn get_pools(&self) -> Vec<i64> {
        self.pools.lock().clone()
    }

pub async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        list_buckets_local(&self.drives, ctx, options, &self.sys).await
    }

pub async fn heal_bucket(&self, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        heal_bucket_local(&self.drives, ctx, bucket, options, &self.sys).await
    }

pub async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        get_bucket_info_local(&self.drives, ctx, bucket, options, &self.sys).await
    }

pub async fn make_bucket(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        make_bucket_local(&self.drives, ctx, bucket, options).await
    }

pub async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        delete_bucket_local(&self.drives, ctx, bucket, options).await
    }
}

#[async_trait]
impl PeerS3Client for LocalPeerS3Client {
    async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        LocalPeerS3Client::list_buckets(self, ctx, options).await
    }
    async fn heal_bucket(&self, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        LocalPeerS3Client::heal_bucket(self, ctx, bucket, options).await
    }
    async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        LocalPeerS3Client::get_bucket_info(self, ctx, bucket, options).await
    }
    async fn make_bucket(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        LocalPeerS3Client::make_bucket(self, ctx, bucket, options).await
    }
    async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        LocalPeerS3Client::delete_bucket(self, ctx, bucket, options).await
    }
    fn get_host(&self) -> String {
        LocalPeerS3Client::get_host(self)
    }
    fn set_pools(&self, pools: Vec<i64>) {
        LocalPeerS3Client::set_pools(self, pools)
    }
    fn get_pools(&self) -> Vec<i64> {
        LocalPeerS3Client::get_pools(self)
    }
}
