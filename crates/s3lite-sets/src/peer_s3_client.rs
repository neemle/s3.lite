//! Facade over s3lite-rpc-client plus the cluster-level fan-out that still needs the erasure helpers
//! (`reduceWriteQuorumErrs`, `bucketOpIgnoredErrs`, `isAllBucketsNotFound`) and the local bucket operations:
//! `localPeerS3Client` (this node's side of `peerS3Client`), `S3PeerSys` and `newPeerS3Clients`.
#![warn(unused_must_use)]
use anyhow::Result;
use crate::local_bucket_operations::{
    bucket_op_ignored_errs, delete_bucket_local, get_bucket_info_local, heal_bucket_local,
    list_buckets_local, make_bucket_local,
};
use s3lite_erasure::cmd::reduce_write_quorum_errs;
use s3lite_heal::heal_bucket;
use s3lite_heal::mrf::MrfQueue;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_kernel::fan_out::fan_out_all;
use s3lite_objects::object_layer_deps::ObjectLayerDeps;
use s3lite_ports::cmd::LocalDrives;
use s3lite_ports::cmd::object_api_interface::{DeleteBucketOptions, MakeBucketOptions};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_rpc_client::cmd::peer_s3_client::new_peer_s3_client;
use s3lite_service_core::cmd::{buckets, pools};
use s3lite_service_core::cmd::heal_types::PartialOperation;
use s3lite_service_core::cmd::hub_ports::PeerDirectory;
use s3lite_service_core::cmd::pools_types::is_all_buckets_not_found;
use s3lite_types::cmd::{BucketInfo, to_object_err};
use s3lite_types::cmd::bucket_options::BucketOptions;
use s3lite_types::cmd::endpoint::{EndpointServerPools, Node};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::prelude::Error;
use std::collections::HashMap;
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
use s3lite_time::Timestamp;
use async_trait::async_trait;
use crate::admin_types;
use s3lite_ctx::Ctx;

pub use s3lite_rpc_client::cmd::peer_s3_client::*;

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

// S3PeerSys - S3 peer call system.
pub struct S3PeerSys {
    pub peer_clients: Vec<Arc<dyn PeerS3Client>>, // Excludes self
    pub pools_count: usize,
    // the heal state buckets that lost quorum are queued on
    pub heal: &'static HealState,
}

// NewS3PeerSys - creates new S3 peer calls.
pub fn new_s3_peer_sys(endpoints: &EndpointServerPools, deps: &ObjectLayerDeps) -> S3PeerSys {
    S3PeerSys {
        peer_clients: new_peer_s3_clients(endpoints, deps),
        pools_count: endpoints.len(),
        heal: deps.heal,
    }
}

/// The error slots of the peers that serve one pool, taken out of the per-peer errors of a fan-out.
struct PoolErrors {
    slots: Vec<Option<Error>>,
}

impl PoolErrors {
    fn read_quorum(&self) -> usize {
        self.slots.len() / 2
    }

    fn write_quorum(&self) -> usize {
        self.slots.len() / 2 + 1
    }

    /// The error that survives `quorum` agreeing slots, ignoring the errors a bucket operation tolerates.
    fn reduce(&mut self, ctx: &Ctx, quorum: usize) -> Option<Error> {
        reduce_bucket_errs(ctx, &mut self.slots, quorum)
    }
}

/// `reduce_write_quorum_errs` with the errors a bucket operation tolerates.
fn reduce_bucket_errs(ctx: &Ctx, errs: &mut [Option<Error>], quorum: usize) -> Option<Error> {
    reduce_write_quorum_errs(ctx, errs, &bucket_op_ignored_errs(), quorum as i64)
}

impl S3PeerSys {
    /// Runs `call` on every peer, each on its own task, and returns what the calls produced next to their errors.
    async fn fan_out<Output, Call, Pending>(&self, call: Call) -> (Vec<Output>, Vec<Option<Error>>)
    where
        Output: Default + Send + 'static,
        Call: Fn(Arc<dyn PeerS3Client>) -> Pending,
        Pending: std::future::Future<Output = Result<Output>> + Send + 'static,
    {
        fan_out_all(&self.peer_clients, 0, |client| call(client.clone())).await
    }

    fn serves_pool(&self, peer_index: usize, pool_index: usize) -> bool {
        self.peer_clients[peer_index].get_pools().contains(&(pool_index as i64))
    }

    /// The errors of the peers that serve `pool_index`.
    fn pool_errors(&self, pool_index: usize, errs: &mut [Option<Error>]) -> PoolErrors {
        let slots = errs
            .iter_mut()
            .enumerate()
            .filter(|(peer_index, _)| self.serves_pool(*peer_index, pool_index))
            .map(|(_, slot)| s3lite_errkit::share_slot(slot))
            .collect();
        PoolErrors { slots }
    }

    /// The error of every pool that cannot reach write quorum, in pool order.
    fn write_quorum_failures(&self, ctx: &Ctx, errs: &mut [Option<Error>]) -> Vec<Error> {
        (0..self.pools_count)
            .filter_map(|pool_index| {
                let mut pool = self.pool_errors(pool_index, errs);
                let quorum = pool.write_quorum();
                pool.reduce(ctx, quorum)
            })
            .collect()
    }

    /// Fails with the first pool error when a pool cannot reach read quorum.
    fn check_read_quorum(&self, ctx: &Ctx, errs: &mut [Option<Error>]) -> Result<()> {
        for pool_index in 0..self.pools_count {
            let mut pool = self.pool_errors(pool_index, errs);
            let quorum = pool.read_quorum();
            if let Some(pool_error) = pool.reduce(ctx, quorum) {
                return Err(pool_error);
            }
        }
        Ok(())
    }

    /// The options a bucket heal runs with: without a forced recreate, the bucket is removed where every pool lost it
    /// and recreated otherwise.
    async fn plan_bucket_heal(&self, ctx: &Ctx, bucket: &str, mut options: admin_types::HealOpts) -> admin_types::HealOpts {
        if options.recreate {
            return options;
        }
        let (_, mut probe_errs) = self
            .fan_out(|client| {
                let (ctx, bucket) = (ctx.clone(), bucket.to_string());
                async move { client.get_bucket_info(&ctx, &bucket, BucketOptions::default()).await.map(drop) }
            })
            .await;
        let pool_errs: Vec<Option<Error>> = (0..self.pools_count)
            .map(|pool_index| {
                let mut pool = self.pool_errors(pool_index, &mut probe_errs);
                let quorum = pool.read_quorum();
                pool.reduce(ctx, quorum)
            })
            .collect();
        options.remove = is_all_buckets_not_found(&pool_errs);
        options.recreate = !options.remove;
        options
    }

    // HealBucket - heals buckets at node level
    pub async fn heal_bucket(&self, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        let options = self.plan_bucket_heal(ctx, bucket, options).await;

        let (healed, mut errs) = self
            .fan_out(|client| {
                let (ctx, bucket, options) = (ctx.clone(), bucket.to_string(), options.clone());
                async move { client.heal_bucket(&ctx, &bucket, options).await }
            })
            .await;
        self.check_read_quorum(ctx, &mut errs)?;

        let heal_quorum = errs.len() / 2 + 1;
        if let Some(heal_bucket_err) = reduce_bucket_errs(ctx, &mut errs, heal_quorum) {
            return Err(to_object_err(heal_bucket_err, &[bucket]));
        }

        let mut result = admin_types::HealResultItem {
            type_: admin_types::HEAL_ITEM_BUCKET,
            bucket: bucket.to_string(),
            set_count: -1, // explicitly set an invalid value -1, for bucket heal scenario
            ..Default::default()
        };
        for (item, error) in healed.iter().zip(&errs) {
            if error.is_none() {
                result.before.drives.extend(item.before.drives.iter().cloned());
                result.after.drives.extend(item.after.drives.iter().cloned());
            }
        }
        Ok(result)
    }

    /// Counts, for one pool, on how many serving peers each bucket exists, and moves the buckets that reach `quorum`
    /// into `listed` (a bucket another pool already listed is skipped).
    fn tally_pool_buckets(&self, pool_index: usize, node_buckets: &[Vec<BucketInfo>], quorum: usize, listed: &mut HashMap<String, BucketInfo>) -> HashMap<String, usize> {
        let mut tally: HashMap<String, usize> = HashMap::new();
        let serving = node_buckets.iter().enumerate().filter(|(peer_index, _)| self.serves_pool(*peer_index, pool_index));
        for bucket in serving.flat_map(|(_, buckets)| buckets) {
            if listed.contains_key(&bucket.name) {
                continue;
            }
            let count = tally.entry(bucket.name.clone()).or_insert(0);
            *count += 1;
            if *count >= quorum {
                listed.insert(bucket.name.clone(), bucket.clone());
            }
        }
        tally
    }

    // Buckets that lost quorum could be stale buckets lying around: queue a heal of each of them. This is needed here as
    // they are identified while listing buckets; the bucket metadata system only loads valid buckets.
    fn queue_lost_quorum_heals(&self, tally: &HashMap<String, usize>, quorum: usize) {
        for (bucket_name, count) in tally {
            if *count < quorum {
                self.heal.add_partial_op(PartialOperation {
                    bucket: bucket_name.clone(),
                    queued: Timestamp::now(),
                    ..Default::default()
                });
            }
        }
    }

    // ListBuckets lists buckets across all nodes and returns a consistent view:
    //   - Return an error when a pool cannot return N/2+1 valid bucket information
    //   - For each pool, check if the bucket exists in N/2+1 nodes before including it in the final result
    pub async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        let (node_buckets, mut errs) = self
            .fan_out(|client| {
                let (ctx, options) = (ctx.clone(), options.clone());
                async move { client.list_buckets(&ctx, options).await }
            })
            .await;

        // The list of buckets in a map to avoid duplication
        let mut listed: HashMap<String, BucketInfo> = HashMap::new();
        for pool_index in 0..self.pools_count {
            let mut pool = self.pool_errors(pool_index, &mut errs);
            let quorum = pool.read_quorum();
            if let Some(pool_error) = pool.reduce(ctx, quorum) {
                return Err(pool_error);
            }
            let tally = self.tally_pool_buckets(pool_index, &node_buckets, quorum, &mut listed);
            self.queue_lost_quorum_heals(&tally, quorum);
        }

        let mut result: Vec<BucketInfo> = listed.into_values().collect();
        result.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(result)
    }

    // GetBucketInfo returns bucket stat info about bucket on disk across all peers
    pub async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        let (bucket_infos, mut errs) = self
            .fan_out(|client| {
                let (ctx, bucket, options) = (ctx.clone(), bucket.to_string(), options.clone());
                async move { client.get_bucket_info(&ctx, &bucket, options).await }
            })
            .await;
        self.check_read_quorum(ctx, &mut errs)?;

        match errs.iter().position(Option::is_none) {
            Some(peer_index) => Ok(bucket_infos[peer_index].clone()),
            None => Err(to_object_err(StorageError::VolumeNotFound.into(), &[bucket])),
        }
    }

    // MakeBucket creates bucket across all peers
    pub async fn make_bucket(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        let (_, mut errs) = self
            .fan_out(|client| {
                let (ctx, bucket, options) = (ctx.clone(), bucket.to_string(), options.clone());
                async move { client.make_bucket(&ctx, &bucket, options).await }
            })
            .await;
        match self.write_quorum_failures(ctx, &mut errs).into_iter().next() {
            Some(pool_error) => Err(to_object_err(pool_error, &[bucket])),
            None => Ok(()),
        }
    }

    // DeleteBucket deletes bucket across all peers
    pub async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        let (_, mut errs) = self
            .fan_out(|client| {
                let (ctx, bucket, options) = (ctx.clone(), bucket.to_string(), options.clone());
                async move { client.delete_bucket(&ctx, &bucket, options).await }
            })
            .await;
        let failure = self.write_quorum_failures(ctx, &mut errs).into_iter().find(|pool_error| !s3lite_errkit::has(pool_error, &StorageError::VolumeNotFound));
        let Some(pool_error) = failure else {
            return Ok(());
        };
        if !options.no_recreate {
            // re-create successful deletes, since we are return an error.
            let _ = self.make_bucket(ctx, bucket, MakeBucketOptions::default()).await;
        }
        Err(to_object_err(pool_error, &[bucket]))
    }
}

// newPeerS3Clients creates new peer clients.
pub fn new_peer_s3_clients(endpoints: &EndpointServerPools, deps: &ObjectLayerDeps) -> Vec<Arc<dyn PeerS3Client>> {
    let nodes = endpoints.get_nodes();
    let mut peers: Vec<Arc<dyn PeerS3Client>> = Vec::with_capacity(nodes.len());
    for node in nodes.iter() {
        let client: Arc<dyn PeerS3Client> = if node.is_local {
            Arc::new(LocalPeerS3Client { node: node.clone(), pools: parking_lot::Mutex::new(Vec::new()), drives: deps.drives.clone(), sys: deps.sys.clone() })
        } else {
            new_peer_s3_client(node.clone(), deps.rpc.clone())
        };
        client.set_pools(node.pools.clone());
        peers.push(client);
    }
    peers
}
