use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ctx::Ctx;
use s3lite_erasure::cmd::ReadAt;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::{ObjectDeleter, buckets};
use s3lite_types::reloc::usage_cache::{AllTierStats, DataUsageCache, new_all_tier_stats};
use serde::Deserialize;
use std::io::Read;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::sync::Arc;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_types::cmd::BucketInfo;
use s3lite_types::cmd::BucketUsageInfo;
use s3lite_types::cmd::DataUsageInfo;
use std::time::Duration;
use std::collections::HashMap;
use s3lite_types::cmd::InsufficientReadQuorum;
use crate::cmd::ObjectIO;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_ports::ports::object::ReadRequest;
use anyhow::Result;
use s3lite_types::cmd::StorageError;
use anyhow::anyhow;
use crate::cmd::save_config;
use crate::cmd::scanner_log_once_if;
use s3lite_types::cmd::to_object_err;
// Persistence and object-layer conversions of the data-usage cache. The cache itself (types, codecs, pure helpers) lives
// in s3lite-types (reloc::usage_cache); these methods need the object layer and the bucket types, so they extend it
// through traits with the Go method names (call sites are unchanged: the traits are in scope through the cmd glob).
use async_trait::async_trait;
use rand::RngExt;
use tokio_util::sync::CancellationToken;


/// Conversions of a cache to the admin usage types.
pub trait DataUsageCacheUsage {
    fn dui(&self, path: &str, buckets: &[BucketInfo]) -> DataUsageInfo;
    fn tiers_usage_info(&self, buckets: &[BucketInfo]) -> Option<Box<AllTierStats>>;
    fn buckets_usage_info(&self, buckets: &[BucketInfo]) -> HashMap<String, BucketUsageInfo>;
}

impl DataUsageCacheUsage for DataUsageCache {
    // dui converts the flattened version of the path to admin_types.DataUsageInfo.
    // As a side effect d will be flattened, use a clone if this is not ok.
    fn dui(&self, path: &str, buckets: &[BucketInfo]) -> DataUsageInfo {
        let entry = self.find(path);
        if entry.is_none() {
            // No entry found, return empty.
            return DataUsageInfo::default();
        }
        let entry = entry.unwrap();
        let flat = self.flatten(entry.clone());
        
        DataUsageInfo {
            last_update: self.info.last_update,
            objects_total_count: flat.objects,
            versions_total_count: flat.versions,
            delete_markers_total_count: flat.delete_markers,
            objects_total_size: flat.size as u64,
            buckets_count: entry.children.len() as u64,
            buckets_usage: self.buckets_usage_info(buckets),
            tier_stats: self.tiers_usage_info(buckets),
            ..Default::default()
        }
    }

    fn tiers_usage_info(&self, buckets: &[BucketInfo]) -> Option<Box<AllTierStats>> {
        let mut destination = new_all_tier_stats();
        for bucket in buckets.iter() {
            let entry = self.find(&bucket.name);
            if entry.is_none() {
                continue;
            }
            let flat = self.flatten(entry.unwrap());
            if flat.all_tier_stats.is_none() {
                continue;
            }
            destination.merge(flat.all_tier_stats.as_ref().unwrap());
        }
        if destination.tiers.is_empty() {
            return None;
        }
        Some(destination)
    }

    // bucketsUsageInfo returns the buckets usage info as a map, with
    // key as bucket name
    fn buckets_usage_info(&self, buckets: &[BucketInfo]) -> HashMap<String, BucketUsageInfo> {
        let mut destination: HashMap<String, BucketUsageInfo> = HashMap::with_capacity(buckets.len());
        for bucket in buckets.iter() {
            let entry = self.find(&bucket.name);
            if entry.is_none() {
                continue;
            }
            let flat = self.flatten(entry.unwrap());
            let bui = BucketUsageInfo {
                size: flat.size as u64,
                versions_count: flat.versions,
                objects_count: flat.objects,
                delete_markers_count: flat.delete_markers,
                object_sizes_histogram: flat.obj_sizes.to_map(),
                object_versions_histogram: flat.obj_versions.to_map(),
                ..Default::default()
            };
            destination.insert(bucket.name.clone(), bui);
        }
        destination
    }
}


/// Loading and saving a cache through an `objectIO`.
#[async_trait]
pub trait DataUsageCacheIO {
    async fn load(&mut self, ctx: &CancellationToken, store: Arc<dyn ObjectIO>, name: &str) -> Result<()>;
    async fn save(&self, saves: &tokio::sync::Semaphore, ctx: &CancellationToken, store: Arc<dyn ObjectIO>, name: &str) -> Result<()>;
}


/// The outcome of reading a data usage cache object.
enum CacheRead {
    /// The object does not exist.
    Missing,
    /// The object could not be read for lack of quorum or a storage error.
    Unavailable,
    /// The object was read; `failed` when its content could not be decoded.
    Read { failed: bool },
}

impl CacheRead {
    /// An unreadable or undecodable cache is tried again, a missing one is not.
    fn should_retry(&self) -> bool {
        match self {
            Self::Missing => false,
            Self::Unavailable => true,
            Self::Read { failed } => *failed,
        }
    }
}

/// Reads and decodes one data usage cache object into `cache`.
async fn read_cache_object(cache: &mut DataUsageCache, ctx: &CancellationToken, store: &Arc<dyn ObjectIO>, bucket: &str, object: &str) -> Result<CacheRead> {
    let reader = store.get_object_n_info(ctx, ObjectRef::new(bucket, object), ReadRequest { rs: None, headers: ::http::HeaderMap::new() }, ObjectOptions { no_lock: true, ..Default::default() }).await;
    let mut reader = match reader {
        Ok(reader) => reader,
        Err(error) if s3lite_errkit::find::<_, ObjectNotFound>(&error).is_some() || s3lite_errkit::find::<_, BucketNotFound>(&error).is_some() => return Ok(CacheRead::Missing),
        Err(error) if s3lite_errkit::find::<_, InsufficientReadQuorum>(&error).is_some() || s3lite_errkit::find::<_, StorageError>(&error).is_some() => return Ok(CacheRead::Unavailable),
        Err(error) => return Err(error),
    };
    let data = s3lite_rt::io::read_all(&mut reader.reader).await;
    let failed = match data {
        Ok(data) => cache.deserialize(&mut &data[..]).is_err(),
        Err(_) => true,
    };
    let _ = reader.close(); // Go ignores the returned error
    Ok(CacheRead::Read { failed })
}

/// load := func(name string, timeout time.Duration) (bool, error)
async fn load_attempt(cache: &mut DataUsageCache, ctx: &CancellationToken, store: &Arc<dyn ObjectIO>, name: &str, timeout: Duration) -> Result<bool> {
    // Abandon if more than time.Minute, so we don't hold up scanner.
    // drive timeout by default is 2 minutes, we do not need to wait longer.
    let ctx = ctx.child_token();
    let ctx2 = ctx.clone();
    let _cancel = scopeguard::guard((), move |_| ctx2.cancel());
    // TODO(port): context.WithTimeout -> wrap the whole body in tokio::time::timeout
    let body = async {
        let meta_path = path_join(&[BUCKET_META_PREFIX, name]);
        let read = match read_cache_object(cache, &ctx, store, store.store_sys_dirs().meta(), &meta_path).await? {
            CacheRead::Missing => read_cache_object(cache, &ctx, store, store.store_sys_dirs().buckets(), name).await?,
            read => read,
        };
        Ok(read.should_retry())
    };
    tokio::time::timeout(timeout, body)
        .await
        .unwrap_or_else(|_| Err(anyhow!("context deadline exceeded")))
}

#[async_trait]
impl DataUsageCacheIO for DataUsageCache {
    // load the cache content with name from sysMetaBackgroundOpsBucket.
    // Only backend errors are returned as errors.
    // The loader is optimistic and has no locking, but tries 5 times before giving up.
    // If the object is not found, a nil error with empty data usage cache is returned.
    async fn load(&mut self, ctx: &CancellationToken, store: Arc<dyn ObjectIO>, name: &str) -> Result<()> {
        // By default, empty data usage cache
        *self = DataUsageCache::default();

        // Caches are read+written without locks,
        let mut retries = 0;
        while retries < 5 {
            let retry = match load_attempt(self, ctx, &store, name, Duration::from_secs(60)).await {
                Ok(value) => value,
                Err(error) => {
                    return Err(to_object_err(error, &[store.store_sys_dirs().buckets(), name]));
                }
            };
            if !retry {
                break;
            }
            let r2 = load_attempt(self, ctx, &store, &format!("{name}.bkp"), Duration::from_secs(30)).await;
            if let Ok(retry) = r2
                && !retry {
                    // Only return when we have valid data from the backup
                    break;
                }
            retries += 1;
            let ns = rand::rng().random_range(0..1_000_000_000u64);
            tokio::time::sleep(Duration::from_nanos(ns)).await;
        }

        if retries == 5 {
            scanner_log_once_if(&Ctx::from(ctx), anyhow!("maximum retry reached to load the data usage cache `{name}`"), "retry-loading-data-usage-cache", &[]);
        }

        Ok(())
    }

    // save the content of the cache to sysMetaBackgroundOpsBucket with the provided name.
    // Note that no locking is done when saving.
    async fn save(&self, saves: &tokio::sync::Semaphore, ctx: &CancellationToken, store: Arc<dyn ObjectIO>, name: &str) -> Result<()> {
        let _permit = tokio::select! {
            _ = ctx.cancelled() => {
                return Err(anyhow!("context canceled"));
            }
            permit = saves.acquire() => permit.unwrap(),
        };

        // bytebufferpool.Get() -> Vec<u8>
        let mut buffer: Vec<u8> = Vec::new();

        self.serialize_to(&mut buffer)?;

        // save := func(name string, timeout time.Duration) error
        let save = |name: String, timeout: Duration| {
            let store = store.clone();
            let ctx = ctx.clone();
            let buffer = buffer.clone();
            async move {
                // Abandon if more than a minute, so we don't hold up scanner.
                tokio::time::timeout(
                    timeout,
                    save_config(&Ctx::from(&ctx), &*store, &path_join(&[BUCKET_META_PREFIX, &name]), &buffer),
                )
                .await
                .unwrap_or_else(|_| Err(anyhow!("context deadline exceeded")))
            }
        };

        // drive timeout by default is 2 minutes, we do not need to wait longer.
        let res = save(name.to_string(), Duration::from_secs(60)).await;
        // defer save(name+".bkp", 5*time.Second) // Keep a backup as well
        let _ = save(format!("{name}.bkp"), Duration::from_secs(5)).await;
        res
    }
}
pub use s3lite_types::reloc::usage_cache::*;
