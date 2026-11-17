//! Cluster ports. `peerS3Client` (Go `peerS3Client`, cmd/peer-s3-client.go) is what the bucket fan-out (`S3PeerSys`)
//! asks of one node: list, inspect, create, delete and heal buckets on that node. Implementers: `remotePeerS3Client`
//! (over the grid, in `s3lite-rpc-client`) and `localPeerS3Client` (this node, in the root crate). `peerRESTClient` and
//! `NotificationSys` are still concrete structs of `s3lite-rpc-client` / the root crate, not traits.
use crate::cmd::{BucketOptions, DeleteBucketOptions, MakeBucketOptions};
use crate::prelude::*;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_admin_types as admin_types;
use s3lite_types::cmd::BucketInfo;

/// One node's side of the bucket operations. `SetPools` / `GetPools` record which pools (by index) the node serves, so
/// that the fan-out can compute a quorum per pool.
#[async_trait]
pub trait peerS3Client: Send + Sync {
    async fn ListBuckets(&self, ctx: &Ctx, opts: BucketOptions) -> Result<Vec<BucketInfo>>;
    async fn HealBucket(&self, ctx: &Ctx, bucket: &str, opts: admin_types::HealOpts) -> Result<admin_types::HealResultItem>;
    async fn GetBucketInfo(&self, ctx: &Ctx, bucket: &str, opts: BucketOptions) -> Result<BucketInfo>;
    async fn MakeBucket(&self, ctx: &Ctx, bucket: &str, opts: MakeBucketOptions) -> Result<()>;
    async fn DeleteBucket(&self, ctx: &Ctx, bucket: &str, opts: DeleteBucketOptions) -> Result<()>;

    fn GetHost(&self) -> String;
    fn SetPools(&self, p: Vec<i64>);
    fn GetPools(&self) -> Vec<i64>;
}

/// Port-side name of [`peerS3Client`].
pub use self::peerS3Client as PeerS3Client;
