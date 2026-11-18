//! PORT OF go-src/cmd/data-usage.go (165 lines)
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use super::*;
use crate::prelude::*;
use crate::internal::cachevalue;
use tokio_util::sync::CancellationToken;

pub use s3lite_types::reloc::usage_cache::dataUsageRoot;

pub(crate) const dataUsageObjName: &str = ".usage.json";
pub(crate) const dataUsageObjNamePath: &str = const_format::concatcp!(bucketMetaPrefix, SlashSeparator, dataUsageObjName);
pub(crate) const dataUsageBloomName: &str = ".bloomcycle.bin";
pub(crate) const dataUsageBloomNamePath: &str = const_format::concatcp!(bucketMetaPrefix, SlashSeparator, dataUsageBloomName);

pub(crate) const backgroundHealInfoPath: &str = const_format::concatcp!(bucketMetaPrefix, SlashSeparator, ".background-heal.json");

pub const dataUsageCacheName: &str = ".usage-cache.bin";

// storeDataUsageInBackend will store all objects sent on the dui channel until closed.
pub(crate) async fn storeDataUsageInBackend(ctx: &CancellationToken, objAPI: Arc<dyn ObjectLayer>, mut dui: tokio::sync::mpsc::Receiver<DataUsageInfo>) {
    let mut attempts = 1;
    let cctx = Ctx::from(ctx);
    while let Some(dataUsageInfo) = dui.recv().await {
        let dataUsageJSON = match serde_json::to_vec(&dataUsageInfo) {
            Ok(v) => v,
            Err(err) => {
                scannerLogIf(&cctx, anyhow::Error::from(err), &[]);
                continue;
            }
        };
        if attempts > 10 {
            let _ = saveConfig(&cctx, &objAPI, &format!("{dataUsageObjNamePath}.bkp"), &dataUsageJSON).await; // Save a backup every 10th update.
            attempts = 1;
        }
        if let Err(err) = saveConfig(&cctx, &objAPI, dataUsageObjNamePath, &dataUsageJSON).await {
            scannerLogOnceIf(&cctx, err, dataUsageObjNamePath, &[]);
        }
        attempts += 1;
    }
}


// loadPrefixUsageFromBackend returns prefix usages found in passed buckets
//
//	e.g.:  /testbucket/prefix => 355601334
pub async fn loadPrefixUsageFromBackend(ctx: &CancellationToken, objAPI: Arc<dyn ObjectLayer>, bucket: &str) -> Result<HashMap<String, u64>> {
    let Some(z) = objAPI.as_any().downcast_ref::<erasureServerPools>() else {
        // Prefix usage is empty
        return Ok(HashMap::new());
    };

    let cache = Arc::new(tokio::sync::Mutex::new(dataUsageCache::default()));

    let bucket_owned = bucket.to_string();
    let serverPools = z.serverPools.clone();
    let ctxc = ctx.clone();
    z.deps.scanner.prefix_usage_cache.InitOnceAsync(
        Duration::from_secs(30),
        // No need to fail upon Update() error, fallback to old value.
        cachevalue::Opts { ReturnLastGood: true, NoWait: true, ..Default::default() },
        Arc::new(move || -> futures::future::BoxFuture<'static, Result<HashMap<String, u64>>> {
            let cache = cache.clone();
            let bucket = bucket_owned.clone();
            let serverPools = serverPools.clone();
            let ctx = ctxc.clone();
            // cachevalue's async update function: the scan is awaited by GetAsync.
            Box::pin(async move {
                let mut m: HashMap<String, u64> = HashMap::new();
                for pool in serverPools.iter() {
                    for er in pool.sets.iter() {
                        // Load bucket usage prefixes
                        let mut cache = cache.lock().await;
                        let ok = matches!(
                            tokio::time::timeout(
                                Duration::from_secs(2),
                                cache.load(&ctx, er.clone(), &format!("{bucket}{slashSeparator}{dataUsageCacheName}"))
                            )
                            .await,
                            Ok(Ok(_))
                        );
                        if ok {
                            let root = cache.find(&bucket);
                            if root.is_none() {
                                // We dont have usage information for this bucket in this
                                // set, go to the next set
                                continue;
                            }
                            let root = root.unwrap();

                            for (id, usageInfo) in cache.flattenChildrens(&root) {
                                let prefix = decodeDirObject(id.strip_prefix(&format!("{bucket}{slashSeparator}")).unwrap_or(&id));
                                // decodeDirObject to avoid any __XLDIR__ objects
                                *m.entry(prefix).or_insert(0) += usageInfo.Size as u64;
                            }
                        }
                    }
                }
                Ok(m)
            })
        }),
    );

    z.deps.scanner.prefix_usage_cache.GetAsync().await
}

pub async fn loadDataUsageFromBackend(ctx: &CancellationToken, objAPI: Arc<dyn ObjectLayer>) -> Result<DataUsageInfo> {
    let cctx = Ctx::from(ctx);
    let mut buf = readConfig(&cctx, &objAPI, dataUsageObjNamePath).await;
    if buf.is_err() {
        buf = readConfig(&cctx, &objAPI, &format!("{dataUsageObjNamePath}.bkp")).await;
        if let Err(err) = &buf {
            if s3lite_errkit::has(err, &ConfigError::NotFound) {
                return Ok(DataUsageInfo::default());
            }
            return Err(toObjectErr(buf.unwrap_err(), &[objAPI.sys_dirs().meta(), dataUsageObjNamePath]));
        }
    }
    let buf = buf.unwrap();

    let mut dataUsageInfo: DataUsageInfo = serde_json::from_slice(&buf)?;
    // For forward compatibility reasons, we need to add this code.
    if dataUsageInfo.BucketsUsage.is_empty() {
        dataUsageInfo.BucketsUsage = HashMap::with_capacity(dataUsageInfo.BucketSizes.len());
        for (bucket, size) in dataUsageInfo.BucketSizes.iter() {
            dataUsageInfo.BucketsUsage.insert(bucket.clone(), BucketUsageInfo { Size: *size, ..Default::default() });
        }
    }

    // For backward compatibility reasons, we need to add this code.
    if dataUsageInfo.BucketSizes.is_empty() {
        dataUsageInfo.BucketSizes = HashMap::with_capacity(dataUsageInfo.BucketsUsage.len());
        for (bucket, bui) in dataUsageInfo.BucketsUsage.iter() {
            dataUsageInfo.BucketSizes.insert(bucket.clone(), bui.Size);
        }
    }
    // For forward compatibility reasons, we need to add this code.
    let usages: Vec<(String, BucketUsageInfo)> = dataUsageInfo.BucketsUsage.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    for (bucket, bui) in usages.iter() {
        if bui.ReplicatedSizeV1 > 0 || bui.ReplicationFailedCountV1 > 0 || bui.ReplicationFailedSizeV1 > 0 || bui.ReplicationPendingCountV1 > 0 {
            // The stored metadata is the source of the role ARN: this legacy fix-up reads old cache files and needs no live system.
            let (stored, _) = readBucketMetadata(&GlobalContext, &objAPI, bucket).await;
            let cfg = if stored.ReplicationConfigXML.is_empty() { None } else { crate::internal::bucket::replication::ParseConfig(&mut std::io::Cursor::new(&stored.ReplicationConfigXML)).ok() };
            if let Some(cfg) = cfg
                && !cfg.RoleArn.is_empty() {
                    dataUsageInfo.ReplicationInfo.insert(
                        cfg.RoleArn.clone(),
                        BucketTargetUsageInfo {
                            ReplicationFailedSize: bui.ReplicationFailedSizeV1,
                            ReplicationFailedCount: bui.ReplicationFailedCountV1,
                            ReplicatedSize: bui.ReplicatedSizeV1,
                            ReplicationPendingCount: bui.ReplicationPendingCountV1,
                            ReplicationPendingSize: bui.ReplicationPendingSizeV1,
                            ..Default::default()
                        },
                    );
                }
        }
    }
    Ok(dataUsageInfo)
}

