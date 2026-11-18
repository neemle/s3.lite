//! Facade over s3lite-rpc-client plus the cluster-level fan-out that still needs the erasure helpers
//! (`reduceWriteQuorumErrs`, `bucketOpIgnoredErrs`, `isAllBucketsNotFound`) and the local bucket operations:
//! `localPeerS3Client` (this node's side of `peerS3Client`), `S3PeerSys` and `newPeerS3Clients`.
#![warn(unused_must_use)]
use super::*;
use s3lite_time::Timestamp;
use crate::prelude::*;
use async_trait::async_trait;
use crate::admin_types;
use crate::pkg::sync::errgroup;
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
        let l = self;
        l.node.host.clone()
    }

    pub fn set_pools(&self, p: Vec<i64>) {
        let l = self;
        let mut pools = vec![0i64; p.len()];
        pools.copy_from_slice(&p);
        *l.pools.lock() = pools;
    }

    pub fn get_pools(&self) -> Vec<i64> {
        let l = self;
        l.pools.lock().clone()
    }

    pub async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        let l = self;
        list_buckets_local(&l.drives, ctx, options, &l.sys).await
    }

    pub async fn heal_bucket(&self, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        let l = self;
        heal_bucket_local(&l.drives, ctx, bucket, options, &l.sys).await
    }

    pub async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        let l = self;
        get_bucket_info_local(&l.drives, ctx, bucket, options, &l.sys).await
    }

    pub async fn make_bucket(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        let l = self;
        make_bucket_local(&l.drives, ctx, bucket, options).await
    }

    pub async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        let l = self;
        delete_bucket_local(&l.drives, ctx, bucket, options).await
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
    pub peer_clients: Vec<Option<Arc<dyn PeerS3Client>>>, // Excludes self
    pub pools_count: usize,
    // the heal state buckets that lost quorum are queued on
    pub heal: &'static HealState,
}

// NewS3PeerSys - creates new S3 peer calls.
pub(crate) fn new_s3_peer_sys(endpoints: &EndpointServerPools, deps: &ObjectLayerDeps) -> S3PeerSys {
    S3PeerSys {
        peer_clients: new_peer_s3_clients(endpoints, deps),
        pools_count: endpoints.len(),
        heal: deps.heal,
    }
}

impl S3PeerSys {
    // HealBucket - heals buckets at node level
    pub async fn heal_bucket(&self, ctx: &Ctx, bucket: &str, mut options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        let sys = self;
        let ignored: Vec<&dyn s3lite_errkit::ErrMatch> = BUCKET_OP_IGNORED_ERRS.iter().map(|e| e as &dyn s3lite_errkit::ErrMatch).collect();
        let g = errgroup::with_n_errs(sys.peer_clients.len());

        for (index, client) in sys.peer_clients.iter().enumerate() {
            let client = client.clone();
            let ctx = ctx.clone();
            let bucket = bucket.to_string();
            g.go(async move {
                let client = client.ok_or_else(|| anyhow::Error::new(PeerOfflineError::PeerOffline))?;
                client.get_bucket_info(&ctx, &bucket, BucketOptions::default()).await?;
                Ok(())
            }, index);
        }

        let mut errs = g.wait().await;

        let mut pool_errs: Vec<Option<Error>> = Vec::new();
        for pool_idx in 0..sys.pools_count {
            let mut per_pool_errs: Vec<Option<Error>> = Vec::with_capacity(sys.peer_clients.len());
            for (i, client) in sys.peer_clients.iter().enumerate() {
                if client.as_ref().unwrap().get_pools().contains(&(pool_idx as i64)) {
                    per_pool_errs.push(s3lite_errkit::share_slot(&mut errs[i]));
                }
            }
            let quorum = per_pool_errs.len() / 2;
            pool_errs.push(reduce_write_quorum_errs(ctx, &mut per_pool_errs, &ignored, quorum as i64));
        }

        if !options.recreate {
            // when there is no force recreate look for pool
            // errors to recreate the bucket on all pools.
            options.remove = is_all_buckets_not_found(&pool_errs);
            options.recreate = !options.remove;
        }

        let g = errgroup::with_n_errs(sys.peer_clients.len());
        let heal_bucket_results: Arc<parking_lot::Mutex<Vec<admin_types::HealResultItem>>> =
            Arc::new(parking_lot::Mutex::new(vec![admin_types::HealResultItem::default(); sys.peer_clients.len()]));
        for (index, client) in sys.peer_clients.iter().enumerate() {
            let client = client.clone();
            let ctx = ctx.clone();
            let bucket = bucket.to_string();
            let options = options.clone();
            let heal_bucket_results = heal_bucket_results.clone();
            g.go(async move {
                let client = client.ok_or_else(|| anyhow::Error::new(PeerOfflineError::PeerOffline))?;
                let res = client.heal_bucket(&ctx, &bucket, options).await?;
                heal_bucket_results.lock()[index] = res;
                Ok(())
            }, index);
        }

        let mut errs = g.wait().await;
        let heal_bucket_results = heal_bucket_results.lock().clone();

        for pool_idx in 0..sys.pools_count {
            let mut per_pool_errs: Vec<Option<Error>> = Vec::with_capacity(sys.peer_clients.len());
            for (i, client) in sys.peer_clients.iter().enumerate() {
                if client.as_ref().unwrap().get_pools().contains(&(pool_idx as i64)) {
                    per_pool_errs.push(s3lite_errkit::share_slot(&mut errs[i]));
                }
            }
            let quorum = per_pool_errs.len() / 2;
            if let Some(pool_err) = reduce_write_quorum_errs(ctx, &mut per_pool_errs, &ignored, quorum as i64) {
                return Err(pool_err);
            }
        }

        let heal_quorum = (errs.len() / 2 + 1) as i64;
        if let Some(heal_bucket_err) = reduce_write_quorum_errs(ctx, &mut errs, &ignored, heal_quorum) {
            return Err(to_object_err(heal_bucket_err, &[bucket]));
        }

        let mut res = admin_types::HealResultItem {
            type_: admin_types::HEAL_ITEM_BUCKET,
            bucket: bucket.to_string(),
            set_count: -1, // explicitly set an invalid value -1, for bucket heal scenario
            ..Default::default()
        };

        for (i, err) in errs.iter().enumerate() {
            if err.is_none() {
                res.before.drives.extend(heal_bucket_results[i].before.drives.iter().cloned());
                res.after.drives.extend(heal_bucket_results[i].after.drives.iter().cloned());
            }
        }

        Ok(res)
    }

    // ListBuckets lists buckets across all nodes and returns a consistent view:
    //   - Return an error when a pool cannot return N/2+1 valid bucket information
    //   - For each pool, check if the bucket exists in N/2+1 nodes before including it in the final result
    pub async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        let sys = self;
        let ignored: Vec<&dyn s3lite_errkit::ErrMatch> = BUCKET_OP_IGNORED_ERRS.iter().map(|e| e as &dyn s3lite_errkit::ErrMatch).collect();
        let g = errgroup::with_n_errs(sys.peer_clients.len());

        let node_buckets: Arc<parking_lot::Mutex<Vec<Option<Vec<BucketInfo>>>>> =
            Arc::new(parking_lot::Mutex::new(vec![None; sys.peer_clients.len()]));

        for (index, client) in sys.peer_clients.iter().enumerate() {
            let client = client.clone();
            let ctx = ctx.clone();
            let options = options.clone();
            let node_buckets = node_buckets.clone();
            g.go(async move {
                let client = client.ok_or_else(|| anyhow::Error::new(PeerOfflineError::PeerOffline))?;
                let local_buckets = client.list_buckets(&ctx, options).await?;
                node_buckets.lock()[index] = Some(local_buckets);
                Ok(())
            }, index);
        }

        let mut errs = g.wait().await;
        let node_buckets = node_buckets.lock().clone();

        // The list of buckets in a map to avoid duplication
        let mut result_map: HashMap<String, BucketInfo> = HashMap::new();

        for pool_idx in 0..sys.pools_count {
            let mut per_pool_errs: Vec<Option<Error>> = Vec::with_capacity(sys.peer_clients.len());
            for (i, client) in sys.peer_clients.iter().enumerate() {
                if client.as_ref().unwrap().get_pools().contains(&(pool_idx as i64)) {
                    per_pool_errs.push(s3lite_errkit::share_slot(&mut errs[i]));
                }
            }
            let quorum = per_pool_errs.len() / 2;
            if let Some(pool_err) = reduce_write_quorum_errs(ctx, &mut per_pool_errs, &ignored, quorum as i64) {
                return Err(pool_err);
            }

            let mut buckets_map: HashMap<String, usize> = HashMap::new();
            for (index, buckets) in node_buckets.iter().enumerate() {
                let buckets = match buckets {
                    None => continue,
                    Some(b) => b,
                };
                if !sys.peer_clients[index].as_ref().unwrap().get_pools().contains(&(pool_idx as i64)) {
                    continue;
                }
                for bi in buckets.iter() {
                    let ok = result_map.contains_key(&bi.name);
                    if ok {
                        // Skip it, this bucket is found in another pool
                        continue;
                    }
                    *buckets_map.entry(bi.name.clone()).or_insert(0) += 1;
                    if buckets_map[&bi.name] >= quorum {
                        result_map.insert(bi.name.clone(), bi.clone());
                    }
                }
            }
            // loop through buckets and see if some with lost quorum
            // these could be stale buckets lying around, queue a heal
            // of such a bucket. This is needed here as we identify such
            // buckets here while listing buckets. As part of regular
            // globalBucketMetadataSys.Init() call would get a valid
            // buckets only and not the quourum lost ones like this, so
            // explicit call
            for (bkt_name, count) in buckets_map.iter() {
                if *count < quorum {
                    // Queue a bucket heal task
                    sys.heal.add_partial_op(PartialOperation {
                        bucket: bkt_name.clone(),
                        queued: Timestamp::now(),
                        ..Default::default()
                    });
                }
            }
        }

        let mut result: Vec<BucketInfo> = Vec::with_capacity(result_map.len());
        for (_, bi) in result_map.into_iter() {
            result.push(bi);
        }

        result.sort_by(|a, b| a.name.cmp(&b.name));

        Ok(result)
    }

    // GetBucketInfo returns bucket stat info about bucket on disk across all peers
    pub async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        let sys = self;
        let ignored: Vec<&dyn s3lite_errkit::ErrMatch> = BUCKET_OP_IGNORED_ERRS.iter().map(|e| e as &dyn s3lite_errkit::ErrMatch).collect();
        let g = errgroup::with_n_errs(sys.peer_clients.len());

        let bucket_infos: Arc<parking_lot::Mutex<Vec<BucketInfo>>> =
            Arc::new(parking_lot::Mutex::new(vec![BucketInfo::default(); sys.peer_clients.len()]));
        for (index, client) in sys.peer_clients.iter().enumerate() {
            let client = client.clone();
            let ctx = ctx.clone();
            let bucket = bucket.to_string();
            let options = options.clone();
            let bucket_infos = bucket_infos.clone();
            g.go(async move {
                let client = client.ok_or_else(|| anyhow::Error::new(PeerOfflineError::PeerOffline))?;
                let bucket_info = client.get_bucket_info(&ctx, &bucket, options).await?;
                bucket_infos.lock()[index] = bucket_info;
                Ok(())
            }, index);
        }

        let mut errs = g.wait().await;
        let bucket_infos = bucket_infos.lock().clone();

        for pool_idx in 0..sys.pools_count {
            let mut per_pool_errs: Vec<Option<Error>> = Vec::with_capacity(sys.peer_clients.len());
            for (i, client) in sys.peer_clients.iter().enumerate() {
                if client.as_ref().unwrap().get_pools().contains(&(pool_idx as i64)) {
                    per_pool_errs.push(s3lite_errkit::share_slot(&mut errs[i]));
                }
            }
            let quorum = per_pool_errs.len() / 2;
            if let Some(pool_err) = reduce_write_quorum_errs(ctx, &mut per_pool_errs, &ignored, quorum as i64) {
                return Err(pool_err);
            }
        }

        for (i, err) in errs.iter().enumerate() {
            if err.is_none() {
                return Ok(bucket_infos[i].clone());
            }
        }

        Err(to_object_err(StorageError::VolumeNotFound.into(), &[bucket]))
    }
}

impl S3PeerSys {
    // MakeBucket creates bucket across all peers
    pub async fn make_bucket(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        let sys = self;
        let ignored: Vec<&dyn s3lite_errkit::ErrMatch> = BUCKET_OP_IGNORED_ERRS.iter().map(|e| e as &dyn s3lite_errkit::ErrMatch).collect();
        let g = errgroup::with_n_errs(sys.peer_clients.len());
        for (index, client) in sys.peer_clients.iter().enumerate() {
            let client = client.clone();
            let ctx = ctx.clone();
            let bucket = bucket.to_string();
            let options = options.clone();
            g.go(async move {
                let client = client.ok_or_else(|| anyhow::Error::new(PeerOfflineError::PeerOffline))?;
                client.make_bucket(&ctx, &bucket, options).await
            }, index);
        }
        let mut errs = g.wait().await;

        for pool_idx in 0..sys.pools_count {
            let mut per_pool_errs: Vec<Option<Error>> = Vec::with_capacity(sys.peer_clients.len());
            for (i, client) in sys.peer_clients.iter().enumerate() {
                if client.as_ref().unwrap().get_pools().contains(&(pool_idx as i64)) {
                    per_pool_errs.push(s3lite_errkit::share_slot(&mut errs[i]));
                }
            }
            let quorum = (per_pool_errs.len() / 2 + 1) as i64;
            if let Some(pool_err) = reduce_write_quorum_errs(ctx, &mut per_pool_errs, &ignored, quorum) {
                return Err(to_object_err(pool_err, &[bucket]));
            }
        }
        Ok(())
    }

    // DeleteBucket deletes bucket across all peers
    pub async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        let sys = self;
        let ignored: Vec<&dyn s3lite_errkit::ErrMatch> = BUCKET_OP_IGNORED_ERRS.iter().map(|e| e as &dyn s3lite_errkit::ErrMatch).collect();
        let g = errgroup::with_n_errs(sys.peer_clients.len());
        for (index, client) in sys.peer_clients.iter().enumerate() {
            let client = client.clone();
            let ctx = ctx.clone();
            let bucket = bucket.to_string();
            let options = options.clone();
            g.go(async move {
                let client = client.ok_or_else(|| anyhow::Error::new(PeerOfflineError::PeerOffline))?;
                client.delete_bucket(&ctx, &bucket, options).await
            }, index);
        }
        let mut errs = g.wait().await;

        for pool_idx in 0..sys.pools_count {
            let mut per_pool_errs: Vec<Option<Error>> = Vec::with_capacity(sys.peer_clients.len());
            for (i, client) in sys.peer_clients.iter().enumerate() {
                if client.as_ref().unwrap().get_pools().contains(&(pool_idx as i64)) {
                    per_pool_errs.push(s3lite_errkit::share_slot(&mut errs[i]));
                }
            }
            let quorum = (per_pool_errs.len() / 2 + 1) as i64;
            let pool_err = reduce_write_quorum_errs(ctx, &mut per_pool_errs, &ignored, quorum);
            if let Some(pool_err) = pool_err
                && !s3lite_errkit::has(&pool_err, &StorageError::VolumeNotFound) {
                    if !options.no_recreate {
                        // re-create successful deletes, since we are return an error.
                        let _ = sys.make_bucket(ctx, bucket, MakeBucketOptions::default()).await;
                    }
                    return Err(to_object_err(pool_err, &[bucket]));
                }
        }
        Ok(())
    }
}

// newPeerS3Clients creates new peer clients.
pub fn new_peer_s3_clients(endpoints: &EndpointServerPools, deps: &ObjectLayerDeps) -> Vec<Option<Arc<dyn PeerS3Client>>> {
    let nodes = endpoints.get_nodes();
    let mut peers: Vec<Option<Arc<dyn PeerS3Client>>> = Vec::with_capacity(nodes.len());
    for (i, node) in nodes.iter().enumerate() {
        if node.is_local {
            peers.push(Some(Arc::new(LocalPeerS3Client { node: node.clone(), pools: parking_lot::Mutex::new(Vec::new()), drives: deps.drives.clone(), sys: deps.sys.clone() })));
        } else {
            peers.push(Some(new_peer_s3_client(node.clone(), deps.rpc.clone())));
        }
        peers[i].as_ref().unwrap().set_pools(node.pools.clone());
    }

    peers
}
