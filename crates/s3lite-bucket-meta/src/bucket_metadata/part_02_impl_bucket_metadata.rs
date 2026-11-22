use s3lite_service_core::cmd::AppState;
use std::sync::Arc;
use s3lite_service_core::cmd::BUCKET_LIFECYCLE_CONFIG;
use s3lite_service_core::cmd::BUCKET_METADATA_FILE;
use s3lite_service_core::cmd::BUCKET_METADATA_FORMAT;
use s3lite_service_core::cmd::BUCKET_METADATA_VERSION;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_service_core::cmd::BUCKET_NOTIFICATION_CONFIG;
use s3lite_service_core::cmd::BUCKET_POLICY_CONFIG;
use s3lite_service_core::cmd::BUCKET_QUOTA_CONFIG_FILE;
use s3lite_service_core::cmd::BUCKET_REPLICATION_CONFIG;
use s3lite_service_core::cmd::BUCKET_SSE_CONFIG;
use s3lite_service_core::cmd::BUCKET_TAGGING_CONFIG;
use s3lite_service_core::cmd::BUCKET_TARGETS_FILE;
use s3lite_etcd::cmd::ConfigError;
use s3lite_service_core::cmd::ENABLED_BUCKET_OBJECT_LOCK_CONFIG;
use std::collections::HashMap;
use crate::LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG;
use crate::LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG_FILE;
use s3lite_service_core::cmd::OBJECT_LOCK_CONFIG;
use s3lite_ports::cmd::ObjectOptions;
use anyhow::Result;
use anyhow::anyhow;
use s3lite_service_core::cmd::bucket_targets_kms_context;
use s3lite_service_core::cmd::delete_config;
use s3lite_service_core::cmd::effective_bucket_versioning;
use s3lite_service_core::cmd::encrypt_bucket_metadata;
use s3lite_service_core::cmd::internal_log_if;
use s3lite_service_core::cmd::parse_bucket_quota;
use s3lite_service_core::cmd::parse_bucket_target_config;
use s3lite_service_core::cmd::read_config_with_metadata;
use s3lite_service_core::cmd::save_config;
use s3lite_ctx::Ctx;
use s3lite_xmlio as xml;
use s3lite_kernel::domain::kernel::gojson;
use s3lite_kernel::domain::kernel::pathx;
use s3lite_admin_types as admin_types;
use s3lite_s3client::pkg::tags;
use s3lite_bucket_rules::internal::bucket::cors;
use s3lite_bucket_rules::internal::bucket::encryption as bucketsse;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_bucket_rules::internal::bucket::object::lock as objectlock;
use s3lite_bucket_rules::internal::bucket::replication;
use s3lite_bucket_rules::internal::bucket::versioning;
use s3lite_crypto::internal::crypto;
use s3lite_crypto::internal::kms;
use crate::internal::logger;
use s3lite_sio as sio;
use s3lite_policy::domain::policy;

// The files the configurations of a bucket lived in before they moved into the bucket metadata file.
const LEGACY_CONFIG_FILES: [&str; 10] = [
    LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG_FILE,
    BUCKET_POLICY_CONFIG,
    BUCKET_NOTIFICATION_CONFIG,
    BUCKET_LIFECYCLE_CONFIG,
    BUCKET_QUOTA_CONFIG_FILE,
    BUCKET_SSE_CONFIG,
    BUCKET_TAGGING_CONFIG,
    BUCKET_REPLICATION_CONFIG,
    BUCKET_TARGETS_FILE,
    OBJECT_LOCK_CONFIG,
];

// The parsed form of a configuration document; None when the document is absent.
fn parse_present<T>(document: &[u8], parse: impl FnOnce(&[u8]) -> Result<T>) -> Result<Option<Arc<T>>> {
    if document.is_empty() {
        return Ok(None);
    }
    Ok(Some(Arc::new(parse(document)?)))
}




