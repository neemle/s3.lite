//! The usage of the prefixes of a bucket, collected from the usage caches of the sets of all pools.
#![warn(unused_must_use)]
use s3lite_kernel::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{BucketConfigUpdates, DATA_USAGE_CACHE_NAME};
use s3lite_service_core::cmd::hub_ports::ReplicationStatsUpdates;
use s3lite_sets::HealingTrackerPersist;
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
use std::sync::Arc;
use s3lite_types::reloc::usage_cache::DataUsageCache;
use std::time::Duration;
use crate::cmd::ErasureObjects;
use crate::cmd::ErasureServerPools;
use crate::cmd::ErasureSets;
use std::collections::HashMap;
use anyhow::Result;
use s3lite_kernel::domain::kernel::objnames::decode_dir_object;
use s3lite_kernel::domain::kernel::cachevalue;
use tokio_util::sync::CancellationToken;

// loadPrefixUsageFromBackend returns prefix usages found in passed buckets
//
//	e.g.:  /testbucket/prefix => 355601334
pub async fn load_prefix_usage_of_pools(z: &ErasureServerPools, ctx: &CancellationToken, bucket: &str) -> Result<HashMap<String, u64>> {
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





