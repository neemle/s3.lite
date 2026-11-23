use crate::cmd::{
    BUCKET_LIFECYCLE_CONFIG, BUCKET_NOTIFICATION_CONFIG, BUCKET_POLICY_CONFIG,
    BUCKET_QUOTA_CONFIG_FILE, BUCKET_REPLICATION_CONFIG, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG,
    BUCKET_TARGETS_FILE, BUCKET_VERSIONING_CONFIG, OBJECT_LOCK_CONFIG,
};
use std::sync::LazyLock;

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
