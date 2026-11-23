//! Cluster ports. `peerS3Client` (Go `peerS3Client`, cmd/peer-s3-client.go) is what the bucket fan-out (`S3PeerSys`)
//! asks of one node: list, inspect, create, delete and heal buckets on that node. Implementers: `remotePeerS3Client`
//! (over the grid, in `s3lite-rpc-client`) and `localPeerS3Client` (this node, in the root crate). `peerRESTClient` and
//! `the notification hub` are still concrete structs of `s3lite-rpc-client` / the root crate, not traits.
use crate::cmd::{BucketOptions, DeleteBucketOptions, MakeBucketOptions};
use crate::prelude::Result;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_admin_types as admin_types;
use s3lite_types::cmd::BucketInfo;

/// One node's side of the bucket operations. `SetPools` / `GetPools` record which pools (by index) the node serves, so
/// that the fan-out can compute a quorum per pool.
#[async_trait]
pub trait PeerS3Client: Send + Sync {
    async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>>;
    async fn heal_bucket(&self, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts) -> Result<admin_types::HealResultItem>;
    async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo>;
    async fn make_bucket(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()>;
    async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()>;

    fn get_host(&self) -> String;
    fn set_pools(&self, pools: Vec<i64>);
    fn get_pools(&self) -> Vec<i64>;
}


