//! PORT OF go-src/cmd/data-usage.go (165 lines)
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use super::*;
use crate::prelude::*;
use crate::internal::cachevalue;
use tokio_util::sync::CancellationToken;

pub use s3lite_types::reloc::usage_cache::DATA_USAGE_ROOT;

pub(crate) const DATA_USAGE_OBJ_NAME: &str = ".usage.json";
pub(crate) const DATA_USAGE_OBJ_NAME_PATH: &str = const_format::concatcp!(BUCKET_META_PREFIX, SLASH_SEPARATOR, DATA_USAGE_OBJ_NAME);
pub(crate) const DATA_USAGE_BLOOM_NAME: &str = ".bloomcycle.bin";
pub(crate) const DATA_USAGE_BLOOM_NAME_PATH: &str = const_format::concatcp!(BUCKET_META_PREFIX, SLASH_SEPARATOR, DATA_USAGE_BLOOM_NAME);

pub(crate) const BACKGROUND_HEAL_INFO_PATH: &str = const_format::concatcp!(BUCKET_META_PREFIX, SLASH_SEPARATOR, ".background-heal.json");

pub const DATA_USAGE_CACHE_NAME: &str = ".usage-cache.bin";

// storeDataUsageInBackend will store all objects sent on the dui channel until closed.
pub(crate) async fn store_data_usage_in_backend(ctx: &CancellationToken, obj_api: Arc<dyn ObjectLayer>, mut dui: tokio::sync::mpsc::Receiver<DataUsageInfo>) {
    let mut attempts = 1;
    let cctx = Ctx::from(ctx);
    while let Some(data_usage_info) = dui.recv().await {
        let data_usage_json = match serde_json::to_vec(&data_usage_info) {
            Ok(v) => v,
            Err(err) => {
                scanner_log_if(&cctx, anyhow::Error::from(err), &[]);
                continue;
            }
        };
        if attempts > 10 {
            let _ = save_config(&cctx, &obj_api, &format!("{DATA_USAGE_OBJ_NAME_PATH}.bkp"), &data_usage_json).await; // Save a backup every 10th update.
            attempts = 1;
        }
        if let Err(err) = save_config(&cctx, &obj_api, DATA_USAGE_OBJ_NAME_PATH, &data_usage_json).await {
            scanner_log_once_if(&cctx, err, DATA_USAGE_OBJ_NAME_PATH, &[]);
        }
        attempts += 1;
    }
}


// loadPrefixUsageFromBackend returns prefix usages found in passed buckets
//
//	e.g.:  /testbucket/prefix => 355601334
pub async fn load_prefix_usage_from_backend(ctx: &CancellationToken, obj_api: Arc<dyn ObjectLayer>, bucket: &str) -> Result<HashMap<String, u64>> {
    let Some(z) = obj_api.as_any().downcast_ref::<ErasureServerPools>() else {
        // Prefix usage is empty
        return Ok(HashMap::new());
    };

    let cache = Arc::new(tokio::sync::Mutex::new(DataUsageCache::default()));

    let bucket_owned = bucket.to_string();
    let server_pools = z.server_pools.clone();
    let ctxc = ctx.clone();
    z.deps.scanner.prefix_usage_cache.init_once_async(
        Duration::from_secs(30),
        // No need to fail upon Update() error, fallback to old value.
        cachevalue::Opts { return_last_good: true, no_wait: true, ..Default::default() },
        Arc::new(move || -> futures::future::BoxFuture<'static, Result<HashMap<String, u64>>> {
            let cache = cache.clone();
            let bucket = bucket_owned.clone();
            let server_pools = server_pools.clone();
            let ctx = ctxc.clone();
            // cachevalue's async update function: the scan is awaited by GetAsync.
            Box::pin(async move {
                let mut m: HashMap<String, u64> = HashMap::new();
                for pool in server_pools.iter() {
                    for er in pool.sets.iter() {
                        // Load bucket usage prefixes
                        let mut cache = cache.lock().await;
                        let ok = matches!(
                            tokio::time::timeout(
                                Duration::from_secs(2),
                                cache.load(&ctx, er.clone(), &format!("{bucket}{SLASH_PATH_SEPARATOR}{DATA_USAGE_CACHE_NAME}"))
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

                            for (id, usage_info) in cache.flatten_childrens(&root) {
                                let prefix = decode_dir_object(id.strip_prefix(&format!("{bucket}{SLASH_PATH_SEPARATOR}")).unwrap_or(&id));
                                // decodeDirObject to avoid any __XLDIR__ objects
                                *m.entry(prefix).or_insert(0) += usage_info.size as u64;
                            }
                        }
                    }
                }
                Ok(m)
            })
        }),
    );

    z.deps.scanner.prefix_usage_cache.get_async().await
}

pub async fn load_data_usage_from_backend(ctx: &CancellationToken, obj_api: Arc<dyn ObjectLayer>) -> Result<DataUsageInfo> {
    let cctx = Ctx::from(ctx);
    let mut buffer = read_config(&cctx, &obj_api, DATA_USAGE_OBJ_NAME_PATH).await;
    if buffer.is_err() {
        buffer = read_config(&cctx, &obj_api, &format!("{DATA_USAGE_OBJ_NAME_PATH}.bkp")).await;
        if let Err(error) = &buffer {
            if s3lite_errkit::has(error, &ConfigError::NotFound) {
                return Ok(DataUsageInfo::default());
            }
            return Err(to_object_err(buffer.unwrap_err(), &[obj_api.sys_dirs().meta(), DATA_USAGE_OBJ_NAME_PATH]));
        }
    }
    let buffer = buffer.unwrap();

    let mut data_usage_info: DataUsageInfo = serde_json::from_slice(&buffer)?;
    // For forward compatibility reasons, we need to add this code.
    if data_usage_info.buckets_usage.is_empty() {
        data_usage_info.buckets_usage = HashMap::with_capacity(data_usage_info.bucket_sizes.len());
        for (bucket, size) in data_usage_info.bucket_sizes.iter() {
            data_usage_info.buckets_usage.insert(bucket.clone(), BucketUsageInfo { size: *size, ..Default::default() });
        }
    }

    // For backward compatibility reasons, we need to add this code.
    if data_usage_info.bucket_sizes.is_empty() {
        data_usage_info.bucket_sizes = HashMap::with_capacity(data_usage_info.buckets_usage.len());
        for (bucket, bui) in data_usage_info.buckets_usage.iter() {
            data_usage_info.bucket_sizes.insert(bucket.clone(), bui.size);
        }
    }
    // For forward compatibility reasons, we need to add this code.
    let usages: Vec<(String, BucketUsageInfo)> = data_usage_info.buckets_usage.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    for (bucket, bui) in usages.iter() {
        if bui.replicated_size_v1 > 0 || bui.replication_failed_count_v1 > 0 || bui.replication_failed_size_v1 > 0 || bui.replication_pending_count_v1 > 0 {
            // The stored metadata is the source of the role ARN: this legacy fix-up reads old cache files and needs no live system.
            let (stored, _) = read_bucket_metadata(&GLOBAL_CONTEXT, &obj_api, bucket).await;
            let config = if stored.replication_config_xml.is_empty() { None } else { crate::internal::bucket::replication::parse_config(&mut std::io::Cursor::new(&stored.replication_config_xml)).ok() };
            if let Some(config) = config
                && !config.role_arn.is_empty() {
                    data_usage_info.replication_info.insert(
                        config.role_arn.clone(),
                        BucketTargetUsageInfo {
                            replication_failed_size: bui.replication_failed_size_v1,
                            replication_failed_count: bui.replication_failed_count_v1,
                            replicated_size: bui.replicated_size_v1,
                            replication_pending_count: bui.replication_pending_count_v1,
                            replication_pending_size: bui.replication_pending_size_v1,
                            ..Default::default()
                        },
                    );
                }
        }
    }
    Ok(data_usage_info)
}

