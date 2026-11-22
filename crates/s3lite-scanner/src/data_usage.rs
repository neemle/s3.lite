//! PORT OF go-src/cmd/data-usage.go (165 lines)
#![warn(unused_must_use)]
use std::sync::Arc;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_service_core::cmd::DATA_USAGE_OBJ_NAME_PATH;
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::cmd::DataUsageInfo;
use std::time::Duration;
use s3lite_service_core::cmd::ErasureObjects;
use s3lite_service_core::cmd::ErasureServerPools;
use s3lite_service_core::cmd::ErasureSets;
use std::collections::HashMap;
use s3lite_service_core::cmd::Result;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_kernel::domain::kernel::objnames::decode_dir_object;
use s3lite_service_core::cmd::save_config;
use s3lite_service_core::cmd::scanner_log_if;
use s3lite_service_core::cmd::scanner_log_once_if;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::cachevalue;
use tokio_util::sync::CancellationToken;

pub use s3lite_types::reloc::usage_cache::DATA_USAGE_ROOT;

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





