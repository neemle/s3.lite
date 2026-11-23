use std::sync::Arc;
use s3lite_types::reloc::usage_cache::ReplicationConfig;
use s3lite_bucket_rules::internal::bucket::lifecycle;

/// The lifecycle and replication rules in force for the prefix of a folder.
pub(super) struct PrefixRules {
    pub(super) life_cycle: Option<Arc<lifecycle::Lifecycle>>,
    pub(super) replication: ReplicationConfig,
}
