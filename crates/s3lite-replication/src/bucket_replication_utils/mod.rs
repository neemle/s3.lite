//! PORT OF go-src/cmd/bucket-replication-utils.go (814 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod tests;

mod replicated_infos;
mod parse_replicate;
mod replicate_decision_error;
mod replication_state_target_state;
mod heal_candidate;
mod resync_targets_info;
mod resync_target;
mod replication_resyncer;
mod constants;
mod bucket_replication_resync_status;
mod mrf_replicate_entry;
mod mrf_replicate_entries;

pub use replicated_infos::ReplicatedInfos;
pub use parse_replicate::{
    extract_replicate_diff_opts, get_heal_replicate_object_info, get_replication_state,
    new_bucket_resync_status, parse_replicate_decision, parse_size_from_content_range,
};
pub use replicate_decision_error::ReplicateDecisionError;
pub use replication_state_target_state::ReplicationStateTargetState;
pub use resync_targets_info::ResyncTargetsInfo;
pub use resync_target::ResyncTarget;
pub use replication_resyncer::ReplicationResyncer;
pub use constants::{
    CONTENT_RANGE_REGEXP, MRF_META_FORMAT, MRF_META_VERSION, MRF_META_VERSION_V1, REPLICATION_DIR,
    REPLICATION_MRF_DIR, RESYNC_FILE_NAME, RESYNC_META_FORMAT, RESYNC_META_VERSION,
    RESYNC_META_VERSION_V1,
};
pub use bucket_replication_resync_status::BucketReplicationResyncStatus;
pub use mrf_replicate_entry::MRFReplicateEntry;
pub use mrf_replicate_entries::MRFReplicateEntries;
pub use s3lite_types::reloc::replication::REPL_STATUS_REGEX;
pub use s3lite_types::reloc::replication::ReplicateTargetDecision;
pub use s3lite_types::reloc::replication::new_replicate_target_decision;
pub use s3lite_types::reloc::replication::ReplicateDecision;
pub use s3lite_types::reloc::replication::ResyncDecision;
pub use s3lite_types::reloc::replication::ResyncTargetDecision;
pub use s3lite_types::reloc::replication::ReplicationState;
pub use s3lite_types::reloc::replication::replication_statuses_map;
pub use s3lite_types::reloc::replication::version_purge_statuses_map;
pub use s3lite_types::reloc::replication::get_composite_replication_status;
pub use s3lite_types::reloc::replication::get_composite_version_purge_status;
pub use s3lite_types::reloc::replication::VersionPurgeStatusType;

