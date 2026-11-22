//! PORT OF go-src/cmd/data-usage.go (165 lines)
#![warn(unused_must_use)]
use std::sync::Arc;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_types::cmd::BucketTargetUsageInfo;
use s3lite_types::cmd::BucketUsageInfo;
use s3lite_etcd::cmd::ConfigError;
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::cmd::DataUsageInfo;
use std::time::Duration;
use s3lite_service_core::cmd::ErasureObjects;
use s3lite_service_core::cmd::ErasureServerPools;
use s3lite_service_core::cmd::ErasureSets;
use std::collections::HashMap;
use anyhow::Result;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_kernel::domain::kernel::objnames::decode_dir_object;
use s3lite_service_core::cmd::read_config;
use s3lite_service_core::cmd::save_config;
use s3lite_service_core::cmd::scanner_log_if;
use s3lite_service_core::cmd::scanner_log_once_if;
use s3lite_types::cmd::to_object_err;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::cachevalue;
use tokio_util::sync::CancellationToken;

pub use s3lite_types::reloc::usage_cache::DATA_USAGE_ROOT;

pub const DATA_USAGE_OBJ_NAME: &str = ".usage.json";
pub const DATA_USAGE_OBJ_NAME_PATH: &str = const_format::concatcp!(BUCKET_META_PREFIX, SLASH_SEPARATOR, DATA_USAGE_OBJ_NAME);
pub const DATA_USAGE_BLOOM_NAME: &str = ".bloomcycle.bin";
pub const DATA_USAGE_BLOOM_NAME_PATH: &str = const_format::concatcp!(BUCKET_META_PREFIX, SLASH_SEPARATOR, DATA_USAGE_BLOOM_NAME);

pub const BACKGROUND_HEAL_INFO_PATH: &str = const_format::concatcp!(BUCKET_META_PREFIX, SLASH_SEPARATOR, ".background-heal.json");


// storeDataUsageInBackend will store all objects sent on the dui channel until closed.
pub async fn store_data_usage_in_backend(ctx: &CancellationToken, obj_api: Arc<dyn ObjectLayer>, mut dui: tokio::sync::mpsc::Receiver<DataUsageInfo>) {
    let mut attempts = 1;
    let cctx = Ctx::from(ctx);
    while let Some(data_usage_info) = dui.recv().await {
        let data_usage_json = match serde_json::to_vec(&data_usage_info) {
            Ok(value) => value,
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

    let scan = PrefixUsageScan { ctx: ctx.clone(), server_pools: z.server_pools.clone(), bucket: bucket.to_string(), cache: Arc::new(tokio::sync::Mutex::new(DataUsageCache::default())) };
    z.deps.scanner.prefix_usage_cache.init_once_async(
        Duration::from_secs(30),
        // No need to fail upon Update() error, fallback to old value.
        cachevalue::Opts { return_last_good: true, no_wait: true, ..Default::default() },
        Arc::new(move || scan.update()),
    );

    z.deps.scanner.prefix_usage_cache.get_async().await
}

/// The scan of the prefix usage of a bucket in the sets of all pools.
#[derive(Clone)]
struct PrefixUsageScan {
    ctx: CancellationToken,
    server_pools: Vec<Arc<ErasureSets>>,
    bucket: String,
    cache: Arc<tokio::sync::Mutex<DataUsageCache>>,
}

impl PrefixUsageScan {
    /// cachevalue's async update function: the scan is awaited by GetAsync.
    fn update(&self) -> futures::future::BoxFuture<'static, Result<HashMap<String, u64>>> {
        let scan = self.clone();
        Box::pin(async move { scan.collect().await })
    }

    async fn collect(&self) -> Result<HashMap<String, u64>> {
        let mut usage: HashMap<String, u64> = HashMap::new();
        for set in self.server_pools.iter().flat_map(|pool| pool.sets.iter()) {
            self.add_usage_of_set(set, &mut usage).await;
        }
        Ok(usage)
    }

    async fn add_usage_of_set(&self, set: &Arc<ErasureObjects>, usage: &mut HashMap<String, u64>) {
        // Load bucket usage prefixes
        let mut cache = self.cache.lock().await;
        let cache_name = format!("{}{SLASH_PATH_SEPARATOR}{DATA_USAGE_CACHE_NAME}", self.bucket);
        if !matches!(tokio::time::timeout(Duration::from_secs(2), cache.load(&self.ctx, set.clone(), &cache_name)).await, Ok(Ok(_))) {
            return;
        }
        let Some(root) = cache.find(&self.bucket) else {
            // We dont have usage information for this bucket in this
            // set, go to the next set
            return;
        };

        for (id, usage_info) in cache.flatten_childrens(&root) {
            let prefix = decode_dir_object(id.strip_prefix(&format!("{}{SLASH_PATH_SEPARATOR}", self.bucket)).unwrap_or(&id));
            // decodeDirObject to avoid any __XLDIR__ objects
            *usage.entry(prefix).or_insert(0) += usage_info.size as u64;
        }
    }
}

pub async fn load_data_usage_from_backend(ctx: &CancellationToken, obj_api: Arc<dyn ObjectLayer>) -> Result<DataUsageInfo> {
    let Some(buffer) = read_data_usage_buffer(&Ctx::from(ctx), &obj_api).await? else {
        return Ok(DataUsageInfo::default());
    };

    let mut data_usage_info: DataUsageInfo = serde_json::from_slice(&buffer)?;
    fill_missing_usage_maps(&mut data_usage_info);
    add_legacy_replication_info(&obj_api, &mut data_usage_info).await;
    Ok(data_usage_info)
}

/// The stored data usage; its backup when the file is not readable; none when neither exists.
async fn read_data_usage_buffer(ctx: &Ctx, obj_api: &Arc<dyn ObjectLayer>) -> Result<Option<Vec<u8>>> {
    if let Ok(buffer) = read_config(ctx, obj_api, DATA_USAGE_OBJ_NAME_PATH).await {
        return Ok(Some(buffer));
    }
    match read_config(ctx, obj_api, &format!("{DATA_USAGE_OBJ_NAME_PATH}.bkp")).await {
        Ok(buffer) => Ok(Some(buffer)),
        Err(error) if s3lite_errkit::has(&error, &ConfigError::NotFound) => Ok(None),
        Err(error) => Err(to_object_err(error, &[obj_api.sys_dirs().meta(), DATA_USAGE_OBJ_NAME_PATH])),
    }
}

/// Fills the bucket usage from the bucket sizes (forward compatibility), and the bucket sizes from the bucket usage (backward compatibility).
fn fill_missing_usage_maps(data_usage_info: &mut DataUsageInfo) {
    if data_usage_info.buckets_usage.is_empty() {
        data_usage_info.buckets_usage = data_usage_info.bucket_sizes.iter().map(|(bucket, size)| (bucket.clone(), BucketUsageInfo { size: *size, ..Default::default() })).collect();
    }
    if data_usage_info.bucket_sizes.is_empty() {
        data_usage_info.bucket_sizes = data_usage_info.buckets_usage.iter().map(|(bucket, usage)| (bucket.clone(), usage.size)).collect();
    }
}

/// For forward compatibility reasons: moves the replication numbers of old cache files to the target of the stored replication config.
async fn add_legacy_replication_info(obj_api: &Arc<dyn ObjectLayer>, data_usage_info: &mut DataUsageInfo) {
    let usages: Vec<(String, BucketUsageInfo)> = data_usage_info.buckets_usage.iter().map(|(bucket, usage)| (bucket.clone(), usage.clone())).collect();
    for (bucket, usage) in &usages {
        let has_legacy_numbers = usage.replicated_size_v1 > 0 || usage.replication_failed_count_v1 > 0 || usage.replication_failed_size_v1 > 0 || usage.replication_pending_count_v1 > 0;
        if !has_legacy_numbers {
            continue;
        }
        let Some(role_arn) = stored_role_arn(obj_api, bucket).await else {
            continue;
        };
        data_usage_info.replication_info.insert(
            role_arn,
            BucketTargetUsageInfo {
                replication_failed_size: usage.replication_failed_size_v1,
                replication_failed_count: usage.replication_failed_count_v1,
                replicated_size: usage.replicated_size_v1,
                replication_pending_count: usage.replication_pending_count_v1,
                replication_pending_size: usage.replication_pending_size_v1,
                ..Default::default()
            },
        );
    }
}

/// The role ARN of the stored replication config of a bucket: this legacy fix-up reads old cache files and needs no live system.
async fn stored_role_arn(obj_api: &Arc<dyn ObjectLayer>, bucket: &str) -> Option<String> {
    let (stored, _) = read_bucket_metadata(&GLOBAL_CONTEXT, obj_api, bucket).await;
    if stored.replication_config_xml.is_empty() {
        return None;
    }
    let config = s3lite_bucket_rules::internal::bucket::replication::parse_config(&mut std::io::Cursor::new(&stored.replication_config_xml)).ok()?;
    (!config.role_arn.is_empty()).then_some(config.role_arn)
}
