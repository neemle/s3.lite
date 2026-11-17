// Persistence and object-layer conversions of the data-usage cache. The cache itself (types, codecs, pure helpers) lives
// in s3lite-types (reloc::usage_cache); these methods need the object layer and the bucket types, so they extend it
// through traits with the Go method names (call sites are unchanged: the traits are in scope through the cmd glob).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use async_trait::async_trait;
use rand::Rng;
use tokio_util::sync::CancellationToken;
use s3lite_ctx::Ctx;
use super::*;

pub use s3lite_types::reloc::usage_cache::*;

/// Conversions of a cache to the admin usage types.
pub trait DataUsageCacheUsage {
    fn dui(&self, path: &str, buckets: &[BucketInfo]) -> DataUsageInfo;
    fn tiersUsageInfo(&self, buckets: &[BucketInfo]) -> Option<Box<allTierStats>>;
    fn bucketsUsageInfo(&self, buckets: &[BucketInfo]) -> HashMap<String, BucketUsageInfo>;
}

impl DataUsageCacheUsage for dataUsageCache {
    // dui converts the flattened version of the path to madmin.DataUsageInfo.
    // As a side effect d will be flattened, use a clone if this is not ok.
    fn dui(&self, path: &str, buckets: &[BucketInfo]) -> DataUsageInfo {
        let e = self.find(path);
        if e.is_none() {
            // No entry found, return empty.
            return DataUsageInfo::default();
        }
        let e = e.unwrap();
        let flat = self.flatten(e.clone());
        let dui = DataUsageInfo {
            LastUpdate: self.Info.LastUpdate,
            ObjectsTotalCount: flat.Objects,
            VersionsTotalCount: flat.Versions,
            DeleteMarkersTotalCount: flat.DeleteMarkers,
            ObjectsTotalSize: flat.Size as u64,
            BucketsCount: e.Children.len() as u64,
            BucketsUsage: self.bucketsUsageInfo(buckets),
            TierStats: self.tiersUsageInfo(buckets),
            ..Default::default()
        };
        dui
    }

    fn tiersUsageInfo(&self, buckets: &[BucketInfo]) -> Option<Box<allTierStats>> {
        let mut dst = newAllTierStats();
        for bucket in buckets.iter() {
            let e = self.find(&bucket.Name);
            if e.is_none() {
                continue;
            }
            let flat = self.flatten(e.unwrap());
            if flat.AllTierStats.is_none() {
                continue;
            }
            dst.merge(flat.AllTierStats.as_ref().unwrap());
        }
        if dst.Tiers.len() == 0 {
            return None;
        }
        Some(dst)
    }

    // bucketsUsageInfo returns the buckets usage info as a map, with
    // key as bucket name
    fn bucketsUsageInfo(&self, buckets: &[BucketInfo]) -> HashMap<String, BucketUsageInfo> {
        let mut dst: HashMap<String, BucketUsageInfo> = HashMap::with_capacity(buckets.len());
        for bucket in buckets.iter() {
            let e = self.find(&bucket.Name);
            if e.is_none() {
                continue;
            }
            let flat = self.flatten(e.unwrap());
            let bui = BucketUsageInfo {
                Size: flat.Size as u64,
                VersionsCount: flat.Versions,
                ObjectsCount: flat.Objects,
                DeleteMarkersCount: flat.DeleteMarkers,
                ObjectSizesHistogram: flat.ObjSizes.toMap(),
                ObjectVersionsHistogram: flat.ObjVersions.toMap(),
                ..Default::default()
            };
            dst.insert(bucket.Name.clone(), bui);
        }
        dst
    }
}

#[async_trait]
pub trait objectIO: Send + Sync {
    /// The system directory of the deployment the store belongs to.
    fn store_sys_dirs(&self) -> &SysDirs;
    async fn GetObjectNInfo(&self, ctx: &CancellationToken, bucket: &str, object: &str, rs: Option<HTTPRangeSpec>, h: s3lite_gostd::vendor::net_http::Header, opts: ObjectOptions) -> Result<GetObjectReader>;
    async fn PutObject(&self, ctx: &CancellationToken, bucket: &str, object: &str, data: &mut PutObjReader, opts: ObjectOptions) -> Result<ObjectInfo>;
}

/// Loading and saving a cache through an `objectIO`.
#[async_trait]
pub trait DataUsageCacheIO {
    async fn load(&mut self, ctx: &CancellationToken, store: Arc<dyn objectIO>, name: &str) -> Result<()>;
    async fn save(&self, saves: &tokio::sync::Semaphore, ctx: &CancellationToken, store: Arc<dyn objectIO>, name: &str) -> Result<()>;
}


#[async_trait]
impl DataUsageCacheIO for dataUsageCache {
    // load the cache content with name from sysMetaBackgroundOpsBucket.
    // Only backend errors are returned as errors.
    // The loader is optimistic and has no locking, but tries 5 times before giving up.
    // If the object is not found, a nil error with empty data usage cache is returned.
    async fn load(&mut self, ctx: &CancellationToken, store: Arc<dyn objectIO>, name: &str) -> Result<()> {
        let d = self;
        // By default, empty data usage cache
        *d = dataUsageCache::default();

        // load := func(name string, timeout time.Duration) (bool, error)
        async fn load(d: &mut dataUsageCache, ctx: &CancellationToken, store: &Arc<dyn objectIO>, name: &str, timeout: Duration) -> Result<bool> {
            // Abandon if more than time.Minute, so we don't hold up scanner.
            // drive timeout by default is 2 minutes, we do not need to wait longer.
            let ctx = ctx.child_token();
            let ctx2 = ctx.clone();
            let _cancel = scopeguard::guard((), move |_| ctx2.cancel());
            // TODO(port): context.WithTimeout -> wrap the whole body in tokio::time::timeout
            let body = async {
                let r = store.GetObjectNInfo(&ctx, store.store_sys_dirs().meta(), &pathJoin(&[bucketMetaPrefix, name]), None, s3lite_gostd::vendor::net_http::Header::new(), ObjectOptions { NoLock: true, ..Default::default() }).await;
                let mut r = match r {
                    Ok(r) => r,
                    Err(err) => {
                        if s3lite_errkit::find::<_, ObjectNotFound>(&err).is_some() || s3lite_errkit::find::<_, BucketNotFound>(&err).is_some() {
                            let r = store.GetObjectNInfo(&ctx, store.store_sys_dirs().buckets(), name, None, s3lite_gostd::vendor::net_http::Header::new(), ObjectOptions { NoLock: true, ..Default::default() }).await;
                            let mut r = match r {
                                Ok(r) => r,
                                Err(err) => {
                                    if s3lite_errkit::find::<_, ObjectNotFound>(&err).is_some() || s3lite_errkit::find::<_, BucketNotFound>(&err).is_some() {
                                        return Ok(false);
                                    }
                                    if s3lite_errkit::find::<_, InsufficientReadQuorum>(&err).is_some() || s3lite_errkit::find::<_, StorageError>(&err).is_some() {
                                        return Ok(true);
                                    }
                                    return Err(err);
                                }
                            };
                            let data = s3lite_rt::io::read_all(&mut r.Reader).await;
                            let err = match data { Ok(data) => d.deserialize(&mut &data[..]), Err(e) => Err(e.into()) };
                            let _ = r.Close(); // Go ignores the returned error
                            return Ok(err.is_err());
                        }
                        if s3lite_errkit::find::<_, InsufficientReadQuorum>(&err).is_some() || s3lite_errkit::find::<_, StorageError>(&err).is_some() {
                            return Ok(true);
                        }
                        return Err(err);
                    }
                };
                let data = s3lite_rt::io::read_all(&mut r.Reader).await;
                            let err = match data { Ok(data) => d.deserialize(&mut &data[..]), Err(e) => Err(e.into()) };
                let _ = r.Close(); // Go ignores the returned error
                Ok(err.is_err())
            };
            match tokio::time::timeout(timeout, body).await {
                Ok(v) => v,
                Err(_) => Err(anyhow!("context deadline exceeded")),
            }
        }

        // Caches are read+written without locks,
        let mut retries = 0;
        while retries < 5 {
            let retry = match load(d, ctx, &store, name, Duration::from_secs(60)).await {
                Ok(v) => v,
                Err(err) => {
                    return Err(toObjectErr(err, &[store.store_sys_dirs().buckets(), name]));
                }
            };
            if !retry {
                break;
            }
            let r2 = load(d, ctx, &store, &format!("{}.bkp", name), Duration::from_secs(30)).await;
            if let Ok(retry) = r2 {
                if !retry {
                    // Only return when we have valid data from the backup
                    break;
                }
            }
            retries += 1;
            let ns = rand::thread_rng().gen_range(0..1_000_000_000u64);
            tokio::time::sleep(Duration::from_nanos(ns)).await;
        }

        if retries == 5 {
            scannerLogOnceIf(&Ctx::from(ctx), anyhow!("maximum retry reached to load the data usage cache `{}`", name), "retry-loading-data-usage-cache", &[]);
        }

        Ok(())
    }

    // save the content of the cache to sysMetaBackgroundOpsBucket with the provided name.
    // Note that no locking is done when saving.
    async fn save(&self, saves: &tokio::sync::Semaphore, ctx: &CancellationToken, store: Arc<dyn objectIO>, name: &str) -> Result<()> {
        let d = self;
        let _permit = tokio::select! {
            _ = ctx.cancelled() => {
                return Err(anyhow!("context canceled"));
            }
            p = saves.acquire() => p.unwrap(),
        };

        // bytebufferpool.Get() -> Vec<u8>
        let mut buf: Vec<u8> = Vec::new();

        d.serializeTo(&mut buf)?;

        // save := func(name string, timeout time.Duration) error
        let save = |name: String, timeout: Duration| {
            let store = store.clone();
            let ctx = ctx.clone();
            let buf = buf.clone();
            async move {
                // Abandon if more than a minute, so we don't hold up scanner.
                match tokio::time::timeout(timeout, saveConfig(&Ctx::from(&ctx), &*store, &pathJoin(&[bucketMetaPrefix, &name]), &buf)).await {
                    Ok(v) => v,
                    Err(_) => Err(anyhow!("context deadline exceeded")),
                }
            }
        };

        // drive timeout by default is 2 minutes, we do not need to wait longer.
        let res = save(name.to_string(), Duration::from_secs(60)).await;
        // defer save(name+".bkp", 5*time.Second) // Keep a backup as well
        let _ = save(format!("{}.bkp", name), Duration::from_secs(5)).await;
        res
    }
}
