//! Vocabulary of the bucket meta context that the core and the crates below it share.

#![warn(unused_must_use)]

mod bucket_metadata;
mod bucket_metadata_parse_targets;
mod bucket_metadata_error;
mod constants;
mod bucket_config;
mod bucket_canonical;
mod bucket_config_change;
mod bucket_metadata_update;
mod bucket_metadata_locked_bucket;
mod bucket_config_file;
mod bucket_config_state;

pub use bucket_metadata::BucketMetadata;
pub use bucket_metadata_error::BucketMetadataError;
pub use constants::{
    BUCKET_METADATA_FILE, BUCKET_METADATA_FORMAT, BUCKET_METADATA_VERSION,
    ENABLED_BUCKET_OBJECT_LOCK_CONFIG, ENABLED_BUCKET_VERSIONING_CONFIG,
    LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG, LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG_FILE,
    REPLICATED_BUCKET_CONFIGS,
};
pub use bucket_config::{
    apply_bucket_config, bucket_config_update_only, bucket_metadata_lock_held,
    bucket_targets_kms_context, compare_bucket_config_states, decrypt_bucket_metadata,
    effective_bucket_versioning, encrypt_bucket_metadata, ensure_bucket_metadata_created,
    get_bucket_quota_size, is_replicated_bucket_config, local_bucket_config_updated_at,
    new_bucket_config_state, new_bucket_metadata, parse_bucket_quota, read_bucket_metadata,
    replicated_bucket_config,
};
pub use bucket_canonical::{
    bucket_config_payload, canonical_bucket_policy, canonical_policy_key, canonical_statement,
    canonical_text, clock_now, enforce_retention_for_deletion, json_of, keyed_by_data,
    policy_payload, rebase_bucket_config_defaults, retention_active_at, retention_protects,
};
pub use bucket_config_change::BucketConfigChange;
pub use bucket_metadata_update::BucketMetadataUpdate;
pub use bucket_metadata_locked_bucket::BucketMetadataLockedBucket;
pub use bucket_config_file::BucketConfigFile;
pub use bucket_config_state::BucketConfigState;

use constants::{LEGACY_CONFIG_FILES};
use bucket_config::{parse_present};
