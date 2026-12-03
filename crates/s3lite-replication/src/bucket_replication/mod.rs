//! PORT OF go-src/cmd/bucket-replication.go (4273 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) mod object_doubles_tests;
#[cfg(test)]
#[path = "pool_resync_tests.rs"]
mod pool_resync_tests;
#[cfg(test)]
#[path = "pool_mrf_tests.rs"]
mod pool_mrf_tests;
#[cfg(test)]
mod target_workflow_tests;
#[cfg(test)]
pub(super) mod bucket_config_doubles_tests;
#[cfg(test)]
mod proxy_read_tests;
#[cfg(test)]
mod tagging_proxy_tests;
#[cfg(test)]
mod pool_worker_tests;
#[cfg(test)]
mod pool_mrf_backlog_tests;
#[cfg(test)]
mod pool_mrf_drive_tests;
#[cfg(test)]
#[path = "resyncer_status_tests.rs"]
mod resyncer_status_tests;
#[cfg(test)]
#[path = "delete_replication_tests.rs"]
mod delete_replication_tests;
#[cfg(test)]
#[path = "pool_port_tests.rs"]
mod pool_port_tests;
#[cfg(test)]
#[path = "heal_replication_tests.rs"]
mod heal_replication_tests;
#[cfg(test)]
#[path = "resync_run_tests.rs"]
mod resync_run_tests;
#[cfg(test)]
#[path = "pool_resync_init_tests.rs"]
mod pool_resync_init_tests;
#[cfg(test)]
#[path = "bucket_diff_tests.rs"]
mod bucket_diff_tests;
#[cfg(test)]
#[path = "resync_worker_tests.rs"]
mod resync_worker_tests;

mod constants;
mod replication_replicate;
mod target_replication;
mod target_resync;
mod resync_replication;
mod must_replicate_options;
mod object_info_must_replicate;
mod as_std_url;
mod bucket_target_sys_slot;
mod delete_check;
mod delete_replication;
mod target_deletion;
mod replica_comparison;
mod object_replication;
mod target_replication_task;
mod head_outcome;
mod target_comparison;
mod metadata_copy;
mod deleted_object_replication_info;
mod creation_state;
mod replication_pool;
mod replication_pool_queue_grow;
mod replication_pool_persist_save;
mod replication_pool_get;
mod replication_worker_operation;
mod shared_queue;
mod worker_kind;
mod pool_sizing;
mod repl_worker_rx;
mod queue_kind;
mod worker_sender;
mod proxy_result;
mod proxied_read;
mod proxy_request;
mod head_attempt;
mod tagging_proxy_target;
mod tagging_proxy;
mod replication_config_resync;
mod replication_resyncer_impls;
mod err_resync_canceled;
mod resync_results;
mod resync_run;
mod resync_progress;
mod resync_worker;
mod resync_trace;
mod replication_diff;
mod replication_heal;
mod mrf_event;

pub use constants::{
    CREATION_CURRENT, CREATION_STALE, CREATION_UNVERIFIED, MRF_MAX_ENTRIES, MRF_QUEUE_INTERVAL,
    MRF_RETRY_LIMIT, MRF_SAVE_INTERVAL, MRF_WORKER_AUTO_DEFAULT, MRF_WORKER_MAX_LIMIT,
    MRF_WORKER_MIN_LIMIT, REPLICATE_ALL, REPLICATE_DELETE_API, REPLICATE_EXISTING,
    REPLICATE_EXISTING_DELETE, REPLICATE_HEAL, REPLICATE_HEAL_DELETE, REPLICATE_ILM_DELETE,
    REPLICATE_INCOMING_DELETE, REPLICATE_METADATA, REPLICATE_MRF, REPLICATE_NONE,
    REPLICATE_OBJECT_API, RESYNC_PARALLEL_ROUTINES, RESYNC_TIME_INTERVAL, RESYNC_WORKER_CNT,
    THROTTLE_DEADLINE, WORKER_AUTO_DEFAULT, WORKER_MIN_LIMIT,
};
pub use replication_replicate::{
    check_replicate_delete, configured_replication, get_copy_obj_metadata,
    get_must_replicate_options, has_replication_rules, mark_offline_when_down, must_replicate,
    replicate_delete, resync_timestamp, rfc3339_nano, send_not_tracked, send_replication_event,
    serr_is, set_header_once, t_is_zero, target_lacks_version,
};
pub use target_replication::{
    delete_marker_creation_state, filter_replication_status_metadata, get_proxy_targets,
    init_background_replication, new_replication_pool, proxy_get_to_replication_target,
    proxy_head_to_rep_target, proxy_head_to_replication_target, purge_replication_status,
    queue_replicate_deletes_wrapper, replicate_object, retention_removed_at_source,
    target_retention_confirmed_absent,
};
pub use target_resync::{
    final_resync_status, newresyncer, proxy_get_tagging_to_rep_target,
    proxy_tagging_to_rep_target, read_tagging_proxy_targets, resync_result_for, resync_target,
    resync_target_succeeded, schedule_replication, schedule_replication_delete,
    start_resync_results,
};
pub use resync_replication::{
    enqueue_replication_heal_in, get_replication_diff, ilm_expiry_replication_task,
    load_bucket_resync_metadata, object_needs_resync_for_arn, queue_replication_heal,
    save_resync_status, schedule_ilm_expiry_replication_task, send_unless_canceled,
    with_ilm_expiry_replication_in,
};
pub use must_replicate_options::MustReplicateOptions;
pub use object_info_must_replicate::ObjectInfoMustReplicate;
pub use as_std_url::AsStdUrl;
pub use bucket_target_sys_slot::BucketTargetSysSlot;
pub use delete_check::DeleteCheck;
pub use target_deletion::TargetDeletion;
pub use replica_comparison::ReplicaComparison;
pub use target_replication_task::TargetReplication;
pub use head_outcome::HeadOutcome;
pub use target_comparison::TargetComparison;
pub use metadata_copy::MetadataCopy;
pub use deleted_object_replication_info::DeletedObjectReplicationInfo;
pub use creation_state::CreationState;
pub use replication_pool::ReplicationPool;
pub use replication_worker_operation::ReplicationWorkerOperation;
pub use shared_queue::SharedQueue;
pub use worker_kind::WorkerKind;
pub use repl_worker_rx::ReplWorkerRx;
pub use proxy_result::ProxyResult;
pub use proxy_request::ProxyRequest;
pub use tagging_proxy_target::TaggingProxyTarget;
pub use replication_config_resync::ReplicationConfigResync;
pub use err_resync_canceled::ErrResyncCanceled;
pub use resync_results::ResyncResults;
pub use s3lite_types::reloc::replication::OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP;
pub use s3lite_types::reloc::replication::OBJECT_LOCK_RETENTION_TIMESTAMP;
pub use s3lite_types::reloc::replication::REPLICA_STATUS;
pub use s3lite_types::reloc::replication::REPLICA_TIMESTAMP;
pub use s3lite_types::reloc::replication::REPLICATION_RESET;
pub use s3lite_types::reloc::replication::REPLICATION_SSEC_CHECKSUM_HEADER;
pub use s3lite_types::reloc::replication::REPLICATION_STATUS;
pub use s3lite_types::reloc::replication::REPLICATION_TIMESTAMP;
pub use s3lite_types::reloc::replication::TAGGING_TIMESTAMP;
pub use s3lite_types::reloc::replication::equals;
pub use s3lite_types::reloc::replication::MIN_LARGE_OBJ_SIZE;
pub use s3lite_types::reloc::usage_cache::ReplicationConfig;
pub use s3lite_types::reloc::replication::target_reset_header;

#[cfg(test)]
use resync_replication::{is_resumable, is_valid_marker, send_mrf_reports};
#[cfg(test)]
use replication_diff::ReplicationDiff;
