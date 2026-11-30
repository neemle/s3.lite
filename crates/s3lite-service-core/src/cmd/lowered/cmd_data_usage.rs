//! Items lowered out of `cmd/data_usage` so that the crates form a DAG (services split, phase A).

use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::ports::object::ObjectLayer;
use crate::cmd::read_bucket_metadata;
use std::sync::Arc;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_types::cmd::BucketTargetUsageInfo;
use s3lite_types::cmd::BucketUsageInfo;
use s3lite_etcd::cmd::ConfigError;
use s3lite_types::cmd::DataUsageInfo;
use anyhow::Result;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use crate::cmd::read_config;
use s3lite_types::cmd::to_object_err;
use s3lite_ctx::Ctx;
use tokio_util::sync::CancellationToken;
use s3lite_bucket_types::ObjectIO;

pub const DATA_USAGE_OBJ_NAME: &str = ".usage.json";

pub const DATA_USAGE_OBJ_NAME_PATH: &str = const_format::concatcp!(BUCKET_META_PREFIX, SLASH_SEPARATOR, DATA_USAGE_OBJ_NAME);

pub const DATA_USAGE_CACHE_NAME: &str = ".usage-cache.bin";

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
pub async fn read_data_usage_buffer(ctx: &Ctx, obj_api: &dyn ObjectIO) -> Result<Option<Vec<u8>>> {
    let primary_error = match read_config(ctx, obj_api, DATA_USAGE_OBJ_NAME_PATH).await {
        Ok(buffer) => return Ok(Some(buffer)),
        Err(error) => error,
    };
    let error = match read_config(ctx, obj_api, &format!("{DATA_USAGE_OBJ_NAME_PATH}.bkp")).await {
        Ok(buffer) => return Ok(Some(buffer)),
        Err(error) if s3lite_errkit::has(&error, &ConfigError::NotFound) => primary_error,
        Err(error) => error,
    };
    if s3lite_errkit::has(&error, &ConfigError::NotFound) {
        Ok(None)
    } else {
        Err(to_object_err(error, &[obj_api.store_sys_dirs().meta(), DATA_USAGE_OBJ_NAME_PATH]))
    }
}

/// Fills the bucket usage from the bucket sizes (forward compatibility), and the bucket sizes from the bucket usage (backward compatibility).
pub fn fill_missing_usage_maps(data_usage_info: &mut DataUsageInfo) {
    if data_usage_info.buckets_usage.is_empty() {
        data_usage_info.buckets_usage = data_usage_info.bucket_sizes.iter().map(|(bucket, size)| (bucket.clone(), BucketUsageInfo { size: *size, ..Default::default() })).collect();
    }
    if data_usage_info.bucket_sizes.is_empty() {
        data_usage_info.bucket_sizes = data_usage_info.buckets_usage.iter().map(|(bucket, usage)| (bucket.clone(), usage.size)).collect();
    }
}

/// For forward compatibility reasons: moves the replication numbers of old cache files to the target of the stored replication config.
pub async fn add_legacy_replication_info(obj_api: &Arc<dyn ObjectLayer>, data_usage_info: &mut DataUsageInfo) {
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
pub async fn stored_role_arn(obj_api: &Arc<dyn ObjectLayer>, bucket: &str) -> Option<String> {
    let (stored, _) = read_bucket_metadata(&GLOBAL_CONTEXT, obj_api, bucket).await;
    if stored.replication_config_xml.is_empty() {
        return None;
    }
    s3lite_bucket_rules::internal::bucket::replication::parse_config(&mut std::io::Cursor::new(&stored.replication_config_xml)).ok().map(|config| config.role_arn).filter(|role_arn| !role_arn.is_empty())
}

#[cfg(test)]
#[path = "cmd_data_usage_tests.rs"]
mod cmd_data_usage_tests;

#[cfg(test)]
#[path = "cmd_data_usage_report_tests.rs"]
mod cmd_data_usage_report_tests;
