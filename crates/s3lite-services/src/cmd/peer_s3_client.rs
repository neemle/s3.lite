//! Facade over s3lite-rpc-client plus the cluster-level fan-out that still needs the erasure helpers
//! (`reduceWriteQuorumErrs`, `bucketOpIgnoredErrs`, `isAllBucketsNotFound`) and the local bucket operations:
//! `localPeerS3Client` (this node's side of `peerS3Client`), `S3PeerSys` and `newPeerS3Clients`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use s3lite_time::Timestamp;
use crate::prelude::*;
use async_trait::async_trait;
use crate::madmin;
use crate::internal::grid;
use crate::pkg::sync::errgroup;
use s3lite_ctx::Ctx;
use crate::vendor::errors;

pub use s3lite_rpc_client::cmd::peer_s3_client::*;

pub struct localPeerS3Client {
    pub node: Node,
    pub pools: parking_lot::Mutex<Vec<i64>>,
    // the drives of this node, which the bucket operations of this side run on
    pub drives: Arc<LocalDrives>,
    // the system directory of the deployment
    pub sys: SysDirs,
}

impl localPeerS3Client {
    pub fn GetHost(&self) -> String {
        let l = self;
        l.node.Host.clone()
    }

    pub fn SetPools(&self, p: Vec<i64>) {
        let l = self;
        let mut pools = vec![0i64; p.len()];
        pools.copy_from_slice(&p);
        *l.pools.lock() = pools;
    }

    pub fn GetPools(&self) -> Vec<i64> {
        let l = self;
        l.pools.lock().clone()
    }

    pub async fn ListBuckets(&self, ctx: &Ctx, opts: BucketOptions) -> Result<Vec<BucketInfo>> {
        let l = self;
        listBucketsLocal(&l.drives, ctx, opts, &l.sys).await
    }

    pub async fn HealBucket(&self, ctx: &Ctx, bucket: &str, opts: madmin::HealOpts) -> Result<madmin::HealResultItem> {
        let l = self;
        healBucketLocal(&l.drives, ctx, bucket, opts, &l.sys).await
    }

    pub async fn GetBucketInfo(&self, ctx: &Ctx, bucket: &str, opts: BucketOptions) -> Result<BucketInfo> {
        let l = self;
        getBucketInfoLocal(&l.drives, ctx, bucket, opts, &l.sys).await
    }

    pub async fn MakeBucket(&self, ctx: &Ctx, bucket: &str, opts: MakeBucketOptions) -> Result<()> {
        let l = self;
        makeBucketLocal(&l.drives, ctx, bucket, opts).await
    }

    pub async fn DeleteBucket(&self, ctx: &Ctx, bucket: &str, opts: DeleteBucketOptions) -> Result<()> {
        let l = self;
        deleteBucketLocal(&l.drives, ctx, bucket, opts).await
    }
}

#[async_trait]
impl peerS3Client for localPeerS3Client {
    async fn ListBuckets(&self, ctx: &Ctx, opts: BucketOptions) -> Result<Vec<BucketInfo>> {
        localPeerS3Client::ListBuckets(self, ctx, opts).await
    }
    async fn HealBucket(&self, ctx: &Ctx, bucket: &str, opts: madmin::HealOpts) -> Result<madmin::HealResultItem> {
        localPeerS3Client::HealBucket(self, ctx, bucket, opts).await
    }
    async fn GetBucketInfo(&self, ctx: &Ctx, bucket: &str, opts: BucketOptions) -> Result<BucketInfo> {
        localPeerS3Client::GetBucketInfo(self, ctx, bucket, opts).await
    }
    async fn MakeBucket(&self, ctx: &Ctx, bucket: &str, opts: MakeBucketOptions) -> Result<()> {
        localPeerS3Client::MakeBucket(self, ctx, bucket, opts).await
    }
    async fn DeleteBucket(&self, ctx: &Ctx, bucket: &str, opts: DeleteBucketOptions) -> Result<()> {
        localPeerS3Client::DeleteBucket(self, ctx, bucket, opts).await
    }
    fn GetHost(&self) -> String {
        localPeerS3Client::GetHost(self)
    }
    fn SetPools(&self, p: Vec<i64>) {
        localPeerS3Client::SetPools(self, p)
    }
    fn GetPools(&self) -> Vec<i64> {
        localPeerS3Client::GetPools(self)
    }
}

// S3PeerSys - S3 peer call system.
pub struct S3PeerSys {
    pub peerClients: Vec<Option<Arc<dyn peerS3Client>>>, // Excludes self
    pub poolsCount: usize,
    // the heal state buckets that lost quorum are queued on
    pub heal: &'static HealState,
}

// NewS3PeerSys - creates new S3 peer calls.
pub fn NewS3PeerSys(endpoints: &EndpointServerPools, deps: &ObjectLayerDeps) -> S3PeerSys {
    S3PeerSys {
        peerClients: newPeerS3Clients(endpoints, deps),
        poolsCount: endpoints.len(),
        heal: deps.heal,
    }
}

impl S3PeerSys {
    // HealBucket - heals buckets at node level
    pub async fn HealBucket(&self, ctx: &Ctx, bucket: &str, mut opts: madmin::HealOpts) -> Result<madmin::HealResultItem> {
        let sys = self;
        let ignored: Vec<&dyn s3lite_errkit::ErrMatch> = bucketOpIgnoredErrs.iter().map(|e| e as &dyn s3lite_errkit::ErrMatch).collect();
        let g = errgroup::WithNErrs(sys.peerClients.len());

        for (idx, client) in sys.peerClients.iter().enumerate() {
            let client = client.clone();
            let ctx = ctx.clone();
            let bucket = bucket.to_string();
            g.Go(async move {
                let client = match client {
                    None => return Err(anyhow::Error::new(PeerOfflineError::PeerOffline)),
                    Some(c) => c,
                };
                client.GetBucketInfo(&ctx, &bucket, BucketOptions::default()).await?;
                Ok(())
            }, idx);
        }

        let errs = g.Wait().await;

        let mut poolErrs: Vec<Option<Error>> = Vec::new();
        for poolIdx in 0..sys.poolsCount {
            let mut perPoolErrs: Vec<Option<Error>> = Vec::with_capacity(sys.peerClients.len());
            for (i, client) in sys.peerClients.iter().enumerate() {
                if client.as_ref().unwrap().GetPools().contains(&(poolIdx as i64)) {
                    perPoolErrs.push(cloneErr(&errs[i]));
                }
            }
            let quorum = perPoolErrs.len() / 2;
            poolErrs.push(reduceWriteQuorumErrs(ctx, &perPoolErrs, &ignored, quorum as i64));
        }

        if !opts.Recreate {
            // when there is no force recreate look for pool
            // errors to recreate the bucket on all pools.
            opts.Remove = isAllBucketsNotFound(&poolErrs);
            opts.Recreate = !opts.Remove;
        }

        let g = errgroup::WithNErrs(sys.peerClients.len());
        let healBucketResults: Arc<parking_lot::Mutex<Vec<madmin::HealResultItem>>> =
            Arc::new(parking_lot::Mutex::new(vec![madmin::HealResultItem::default(); sys.peerClients.len()]));
        for (idx, client) in sys.peerClients.iter().enumerate() {
            let client = client.clone();
            let ctx = ctx.clone();
            let bucket = bucket.to_string();
            let opts = opts.clone();
            let healBucketResults = healBucketResults.clone();
            g.Go(async move {
                let client = match client {
                    None => return Err(anyhow::Error::new(PeerOfflineError::PeerOffline)),
                    Some(c) => c,
                };
                let res = client.HealBucket(&ctx, &bucket, opts).await?;
                healBucketResults.lock()[idx] = res;
                Ok(())
            }, idx);
        }

        let errs = g.Wait().await;
        let healBucketResults = healBucketResults.lock().clone();

        for poolIdx in 0..sys.poolsCount {
            let mut perPoolErrs: Vec<Option<Error>> = Vec::with_capacity(sys.peerClients.len());
            for (i, client) in sys.peerClients.iter().enumerate() {
                if client.as_ref().unwrap().GetPools().contains(&(poolIdx as i64)) {
                    perPoolErrs.push(cloneErr(&errs[i]));
                }
            }
            let quorum = perPoolErrs.len() / 2;
            if let Some(poolErr) = reduceWriteQuorumErrs(ctx, &perPoolErrs, &ignored, quorum as i64) {
                return Err(poolErr);
            }
        }

        if let Some(healBucketErr) = reduceWriteQuorumErrs(ctx, &errs, &ignored, (errs.len() / 2 + 1) as i64) {
            return Err(toObjectErr(healBucketErr, &[bucket]));
        }

        let mut res = madmin::HealResultItem {
            Type: madmin::HealItemBucket,
            Bucket: bucket.to_string(),
            SetCount: -1, // explicitly set an invalid value -1, for bucket heal scenario
            ..Default::default()
        };

        for (i, err) in errs.iter().enumerate() {
            if err.is_none() {
                res.Before.Drives.extend(healBucketResults[i].Before.Drives.iter().cloned());
                res.After.Drives.extend(healBucketResults[i].After.Drives.iter().cloned());
            }
        }

        Ok(res)
    }

    // ListBuckets lists buckets across all nodes and returns a consistent view:
    //   - Return an error when a pool cannot return N/2+1 valid bucket information
    //   - For each pool, check if the bucket exists in N/2+1 nodes before including it in the final result
    pub async fn ListBuckets(&self, ctx: &Ctx, opts: BucketOptions) -> Result<Vec<BucketInfo>> {
        let sys = self;
        let ignored: Vec<&dyn s3lite_errkit::ErrMatch> = bucketOpIgnoredErrs.iter().map(|e| e as &dyn s3lite_errkit::ErrMatch).collect();
        let g = errgroup::WithNErrs(sys.peerClients.len());

        let nodeBuckets: Arc<parking_lot::Mutex<Vec<Option<Vec<BucketInfo>>>>> =
            Arc::new(parking_lot::Mutex::new(vec![None; sys.peerClients.len()]));

        for (idx, client) in sys.peerClients.iter().enumerate() {
            let client = client.clone();
            let ctx = ctx.clone();
            let opts = opts.clone();
            let nodeBuckets = nodeBuckets.clone();
            g.Go(async move {
                let client = match client {
                    None => return Err(anyhow::Error::new(PeerOfflineError::PeerOffline)),
                    Some(c) => c,
                };
                let localBuckets = client.ListBuckets(&ctx, opts).await?;
                nodeBuckets.lock()[idx] = Some(localBuckets);
                Ok(())
            }, idx);
        }

        let errs = g.Wait().await;
        let nodeBuckets = nodeBuckets.lock().clone();

        // The list of buckets in a map to avoid duplication
        let mut resultMap: HashMap<String, BucketInfo> = HashMap::new();

        for poolIdx in 0..sys.poolsCount {
            let mut perPoolErrs: Vec<Option<Error>> = Vec::with_capacity(sys.peerClients.len());
            for (i, client) in sys.peerClients.iter().enumerate() {
                if client.as_ref().unwrap().GetPools().contains(&(poolIdx as i64)) {
                    perPoolErrs.push(cloneErr(&errs[i]));
                }
            }
            let quorum = perPoolErrs.len() / 2;
            if let Some(poolErr) = reduceWriteQuorumErrs(ctx, &perPoolErrs, &ignored, quorum as i64) {
                return Err(poolErr);
            }

            let mut bucketsMap: HashMap<String, usize> = HashMap::new();
            for (idx, buckets) in nodeBuckets.iter().enumerate() {
                let buckets = match buckets {
                    None => continue,
                    Some(b) => b,
                };
                if !sys.peerClients[idx].as_ref().unwrap().GetPools().contains(&(poolIdx as i64)) {
                    continue;
                }
                for bi in buckets.iter() {
                    let ok = resultMap.contains_key(&bi.Name);
                    if ok {
                        // Skip it, this bucket is found in another pool
                        continue;
                    }
                    *bucketsMap.entry(bi.Name.clone()).or_insert(0) += 1;
                    if bucketsMap[&bi.Name] >= quorum {
                        resultMap.insert(bi.Name.clone(), bi.clone());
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
            for (bktName, count) in bucketsMap.iter() {
                if *count < quorum {
                    // Queue a bucket heal task
                    sys.heal.addPartialOp(PartialOperation {
                        Bucket: bktName.clone(),
                        Queued: Timestamp::now(),
                        ..Default::default()
                    });
                }
            }
        }

        let mut result: Vec<BucketInfo> = Vec::with_capacity(resultMap.len());
        for (_, bi) in resultMap.into_iter() {
            result.push(bi);
        }

        result.sort_by(|a, b| a.Name.cmp(&b.Name));

        Ok(result)
    }

    // GetBucketInfo returns bucket stat info about bucket on disk across all peers
    pub async fn GetBucketInfo(&self, ctx: &Ctx, bucket: &str, opts: BucketOptions) -> Result<BucketInfo> {
        let sys = self;
        let ignored: Vec<&dyn s3lite_errkit::ErrMatch> = bucketOpIgnoredErrs.iter().map(|e| e as &dyn s3lite_errkit::ErrMatch).collect();
        let g = errgroup::WithNErrs(sys.peerClients.len());

        let bucketInfos: Arc<parking_lot::Mutex<Vec<BucketInfo>>> =
            Arc::new(parking_lot::Mutex::new(vec![BucketInfo::default(); sys.peerClients.len()]));
        for (idx, client) in sys.peerClients.iter().enumerate() {
            let client = client.clone();
            let ctx = ctx.clone();
            let bucket = bucket.to_string();
            let opts = opts.clone();
            let bucketInfos = bucketInfos.clone();
            g.Go(async move {
                let client = match client {
                    None => return Err(anyhow::Error::new(PeerOfflineError::PeerOffline)),
                    Some(c) => c,
                };
                let bucketInfo = client.GetBucketInfo(&ctx, &bucket, opts).await?;
                bucketInfos.lock()[idx] = bucketInfo;
                Ok(())
            }, idx);
        }

        let errs = g.Wait().await;
        let bucketInfos = bucketInfos.lock().clone();

        for poolIdx in 0..sys.poolsCount {
            let mut perPoolErrs: Vec<Option<Error>> = Vec::with_capacity(sys.peerClients.len());
            for (i, client) in sys.peerClients.iter().enumerate() {
                if client.as_ref().unwrap().GetPools().contains(&(poolIdx as i64)) {
                    perPoolErrs.push(cloneErr(&errs[i]));
                }
            }
            let quorum = perPoolErrs.len() / 2;
            if let Some(poolErr) = reduceWriteQuorumErrs(ctx, &perPoolErrs, &ignored, quorum as i64) {
                return Err(poolErr);
            }
        }

        for (i, err) in errs.iter().enumerate() {
            if err.is_none() {
                return Ok(bucketInfos[i].clone());
            }
        }

        Err(toObjectErr(StorageError::VolumeNotFound.into(), &[bucket]))
    }
}

impl S3PeerSys {
    // MakeBucket creates bucket across all peers
    pub async fn MakeBucket(&self, ctx: &Ctx, bucket: &str, opts: MakeBucketOptions) -> Result<()> {
        let sys = self;
        let ignored: Vec<&dyn s3lite_errkit::ErrMatch> = bucketOpIgnoredErrs.iter().map(|e| e as &dyn s3lite_errkit::ErrMatch).collect();
        let g = errgroup::WithNErrs(sys.peerClients.len());
        for (idx, client) in sys.peerClients.iter().enumerate() {
            let client = client.clone();
            let ctx = ctx.clone();
            let bucket = bucket.to_string();
            let opts = opts.clone();
            g.Go(async move {
                let client = match client {
                    None => return Err(anyhow::Error::new(PeerOfflineError::PeerOffline)),
                    Some(c) => c,
                };
                client.MakeBucket(&ctx, &bucket, opts).await
            }, idx);
        }
        let errs = g.Wait().await;

        for poolIdx in 0..sys.poolsCount {
            let mut perPoolErrs: Vec<Option<Error>> = Vec::with_capacity(sys.peerClients.len());
            for (i, client) in sys.peerClients.iter().enumerate() {
                if client.as_ref().unwrap().GetPools().contains(&(poolIdx as i64)) {
                    perPoolErrs.push(cloneErr(&errs[i]));
                }
            }
            if let Some(poolErr) = reduceWriteQuorumErrs(ctx, &perPoolErrs, &ignored, (perPoolErrs.len() / 2 + 1) as i64) {
                return Err(toObjectErr(poolErr, &[bucket]));
            }
        }
        Ok(())
    }

    // DeleteBucket deletes bucket across all peers
    pub async fn DeleteBucket(&self, ctx: &Ctx, bucket: &str, opts: DeleteBucketOptions) -> Result<()> {
        let sys = self;
        let ignored: Vec<&dyn s3lite_errkit::ErrMatch> = bucketOpIgnoredErrs.iter().map(|e| e as &dyn s3lite_errkit::ErrMatch).collect();
        let g = errgroup::WithNErrs(sys.peerClients.len());
        for (idx, client) in sys.peerClients.iter().enumerate() {
            let client = client.clone();
            let ctx = ctx.clone();
            let bucket = bucket.to_string();
            let opts = opts.clone();
            g.Go(async move {
                let client = match client {
                    None => return Err(anyhow::Error::new(PeerOfflineError::PeerOffline)),
                    Some(c) => c,
                };
                client.DeleteBucket(&ctx, &bucket, opts).await
            }, idx);
        }
        let errs = g.Wait().await;

        for poolIdx in 0..sys.poolsCount {
            let mut perPoolErrs: Vec<Option<Error>> = Vec::with_capacity(sys.peerClients.len());
            for (i, client) in sys.peerClients.iter().enumerate() {
                if client.as_ref().unwrap().GetPools().contains(&(poolIdx as i64)) {
                    perPoolErrs.push(cloneErr(&errs[i]));
                }
            }
            let poolErr = reduceWriteQuorumErrs(ctx, &perPoolErrs, &ignored, (perPoolErrs.len() / 2 + 1) as i64);
            if let Some(poolErr) = poolErr {
                if !s3lite_errkit::has(&poolErr, &StorageError::VolumeNotFound) {
                    if !opts.NoRecreate {
                        // re-create successful deletes, since we are return an error.
                        let _ = sys.MakeBucket(ctx, bucket, MakeBucketOptions::default()).await;
                    }
                    return Err(toObjectErr(poolErr, &[bucket]));
                }
            }
        }
        Ok(())
    }
}

// newPeerS3Clients creates new peer clients.
pub fn newPeerS3Clients(endpoints: &EndpointServerPools, deps: &ObjectLayerDeps) -> Vec<Option<Arc<dyn peerS3Client>>> {
    let nodes = endpoints.GetNodes();
    let mut peers: Vec<Option<Arc<dyn peerS3Client>>> = Vec::with_capacity(nodes.len());
    for (i, node) in nodes.iter().enumerate() {
        if node.IsLocal {
            peers.push(Some(Arc::new(localPeerS3Client { node: node.clone(), pools: parking_lot::Mutex::new(Vec::new()), drives: deps.drives.clone(), sys: deps.sys.clone() })));
        } else {
            peers.push(Some(newPeerS3Client(node.clone(), deps.rpc.clone())));
        }
        peers[i].as_ref().unwrap().SetPools(node.Pools.clone());
    }

    peers
}
