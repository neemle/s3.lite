use crate::cmd::*;

/// A config file of a bucket that the archive of the export holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ExportedConfig {
    Policy,
    Notification,
    Lifecycle,
    Sse,
    Tagging,
    Cors,
    Quota,
    ObjectLock,
    Versioning,
    Replication,
    Targets,
}

impl ExportedConfig {
/// Every config file, in the order of the archive.
    pub const ALL: [ExportedConfig; 11] = [
        ExportedConfig::Policy,
        ExportedConfig::Notification,
        ExportedConfig::Lifecycle,
        ExportedConfig::Sse,
        ExportedConfig::Tagging,
        ExportedConfig::Cors,
        ExportedConfig::Quota,
        ExportedConfig::ObjectLock,
        ExportedConfig::Versioning,
        ExportedConfig::Replication,
        ExportedConfig::Targets,
    ];

/// The name of the file in the archive (below the folder of the bucket).
    pub const fn file(self) -> &'static str {
        match self {
            ExportedConfig::Policy => BUCKET_POLICY_CONFIG,
            ExportedConfig::Notification => BUCKET_NOTIFICATION_CONFIG,
            ExportedConfig::Lifecycle => BUCKET_LIFECYCLE_CONFIG,
            ExportedConfig::Sse => BUCKET_SSE_CONFIG,
            ExportedConfig::Tagging => BUCKET_TAGGING_CONFIG,
            ExportedConfig::Cors => BUCKET_CORS_CONFIG,
            ExportedConfig::Quota => BUCKET_QUOTA_CONFIG_FILE,
            ExportedConfig::ObjectLock => OBJECT_LOCK_CONFIG,
            ExportedConfig::Versioning => BUCKET_VERSIONING_CONFIG,
            ExportedConfig::Replication => BUCKET_REPLICATION_CONFIG,
            ExportedConfig::Targets => BUCKET_TARGETS_FILE,
        }
    }
}
