use std::time::Duration;
use crate::cmd::admin_bucket_handlers::ImportedConfig;

/// The largest body of a quota or remote target document.
pub(super) const MAX_TARGET_BODY_SIZE: usize = 1 << 20;

/// The configs that site replication orders by their source time: Object Lock goes before Versioning, whose effective
/// document depends on it (the same list and order as `REPLICATED_BUCKET_CONFIGS`).
pub(crate) const REPLICATED_IMPORTS: [ImportedConfig; 6] = [
    ImportedConfig::ObjectLock,
    ImportedConfig::Versioning,
    ImportedConfig::Policy,
    ImportedConfig::Tagging,
    ImportedConfig::Sse,
    ImportedConfig::Quota,
];

/// The largest zip of bucket metadata that is imported.
pub(super) const MAX_BUCKET_METADATA_IMPORT_SIZE: usize = 1 << 30;

/// Maximum size of a bucket versioning configuration document of the import.
pub(super) const MAX_BUCKET_VERSIONING_CONFIG_SIZE: i64 = 1024 * 1024;

/// How long a replication stream may be silent before it writes the filler that keeps the client connected.
pub(super) const STREAM_TICK: Duration = Duration::from_millis(500);
