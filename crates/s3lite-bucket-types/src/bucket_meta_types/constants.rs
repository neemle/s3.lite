use s3lite_xmlio as xml;
use s3lite_msgp as msgp;
use s3lite_admin_types as admin_types;
use s3lite_bucket_rules::internal::bucket::encryption as bucketsse;
use s3lite_bucket_rules::internal::bucket::object::lock as objectlock;
use s3lite_sio as sio;
use s3lite_host_ports::host::HostPorts;
use s3lite_types::cmd::{BucketOptions, ObjectExistsAsDirectory, ObjectInfo, rekey_metadata};
use s3lite_ports::cmd::ObjectOptions;
use crate::cmd::{
    BUCKET_LIFECYCLE_CONFIG, BUCKET_NOTIFICATION_CONFIG, BUCKET_POLICY_CONFIG,
    BUCKET_QUOTA_CONFIG_FILE, BUCKET_REPLICATION_CONFIG, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG,
    BUCKET_TARGETS_FILE, BUCKET_VERSIONING_CONFIG, EncryptionError, OBJECT_LOCK_CONFIG,
    delete_config, internal_log_if, parse_bucket_policy_strict_bytes, parse_bucket_target_config,
    read_config, read_config_with_metadata, save_config,
};
use anyhow::{Error, Result, anyhow};
use s3lite_ports::ports::object::ObjectLayer;
use std::sync::{Arc, LazyLock};
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_etcd::cmd::ConfigError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use s3lite_types::domain::types::RequestError;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::{gojson, pathx};
use s3lite_s3client::pkg::tags;
use s3lite_bucket_rules::internal::bucket::{cors, lifecycle, replication, versioning};
use crate::internal::{event, logger};
use s3lite_policy::domain::policy;
use s3lite_crypto::internal::crypto::Type;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_crypto::internal::{crypto, kms};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;

pub static ENABLED_BUCKET_VERSIONING_CONFIG: LazyLock<Vec<u8>> = LazyLock::new(|| br#"<VersioningConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Status>Enabled</Status></VersioningConfiguration>"#.to_vec());

pub const BUCKET_METADATA_FORMAT: u16 = 1;

pub const BUCKET_METADATA_VERSION: u16 = 1;

pub const BUCKET_METADATA_FILE: &str = ".metadata.bin";

pub static ENABLED_BUCKET_OBJECT_LOCK_CONFIG: LazyLock<Vec<u8>> = LazyLock::new(|| br#"<ObjectLockConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>"#.to_vec());

pub const LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG: &str = r#"{"x-amz-bucket-object-lock-enabled":true}"#;

// The files the configurations of a bucket lived in before they moved into the bucket metadata file.
pub(super) const LEGACY_CONFIG_FILES: [&str; 10] = [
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

pub const LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG_FILE: &str = "object-lock-enabled.json";

// Only these fields share the site-replication source-time ordering contract.
// Bulk apply/import process Object Lock before Versioning, whose effective
// document depends on it. Periodic heal retains its existing type order.
pub static REPLICATED_BUCKET_CONFIGS: [&str; 6] = [
    OBJECT_LOCK_CONFIG, BUCKET_VERSIONING_CONFIG, BUCKET_POLICY_CONFIG,
    BUCKET_TAGGING_CONFIG, BUCKET_SSE_CONFIG, BUCKET_QUOTA_CONFIG_FILE,
];
