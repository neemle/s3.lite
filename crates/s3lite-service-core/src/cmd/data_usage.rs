//! PORT OF go-src/cmd/data-usage.go (165 lines)
#![warn(unused_must_use)]
use super::*;
use std::sync::Arc;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use crate::cmd::DATA_USAGE_OBJ_NAME_PATH;
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::cmd::DataUsageInfo;
use std::time::Duration;
use std::collections::HashMap;
use anyhow::Result;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_kernel::domain::kernel::objnames::decode_dir_object;
use crate::cmd::save_config;
use crate::cmd::scanner_log_if;
use crate::cmd::scanner_log_once_if;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::cachevalue;
use tokio_util::sync::CancellationToken;

pub use s3lite_types::reloc::usage_cache::DATA_USAGE_ROOT;

pub(crate) const DATA_USAGE_BLOOM_NAME: &str = ".bloomcycle.bin";
pub(crate) const DATA_USAGE_BLOOM_NAME_PATH: &str = const_format::concatcp!(BUCKET_META_PREFIX, SLASH_SEPARATOR, DATA_USAGE_BLOOM_NAME);

pub(crate) const BACKGROUND_HEAL_INFO_PATH: &str = const_format::concatcp!(BUCKET_META_PREFIX, SLASH_SEPARATOR, ".background-heal.json");


// storeDataUsageInBackend will store all objects sent on the dui channel until closed.
pub(crate) async fn store_data_usage_in_backend(ctx: &CancellationToken, obj_api: Arc<dyn ObjectLayer>, mut dui: tokio::sync::mpsc::Receiver<DataUsageInfo>) {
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
pub async fn load_prefix_usage_from_backend(app: &AppState, ctx: &CancellationToken, bucket: &str) -> Result<HashMap<String, u64>> {
    match app.infra.pools.clone() {
        Some(pools) => pools.load_prefix_usage(ctx, bucket).await,
        // Prefix usage is empty
        None => Ok(HashMap::new()),
    }
}
