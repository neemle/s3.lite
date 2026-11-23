//! The replication state bookkeeping: statuses of the targets of an object version, the decision strings and the resync
//! status of a bucket.
use super::*;
use crate::bucket_replication_utils::part_01_t_is_zero::{
    ReplicateDecisionError, ReplicatedInfos, parse_replicate_decision,
};
use crate::bucket_replication_utils::part_02_impl_replication_state::{
    RESYNC_META_VERSION, ReplicationStateTargetState, get_replication_state,
};
use crate::bucket_replication_utils::part_03_impl_resync_status_type::{
    new_bucket_resync_status, parse_size_from_content_range,
};
use s3lite_kernel::domain::kernel::arn;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication_state::replication_state_slots::ReplicationStateSlots;
use s3lite_service_core::cmd::Type;
use s3lite_service_core::cmd::hub_ports::NotificationTargets;
use s3lite_service_core::cmd::replication_types::{
    NO_RESYNC, RESYNC_CANCELED, RESYNC_COMPLETED, RESYNC_FAILED, RESYNC_PENDING, RESYNC_STARTED,
    ReplicatedTargetInfo, TargetReplicationResyncStatus,
};
use s3lite_types::cmd::HTTPRangeSpecMethods;
use s3lite_types::reloc::replication::{ReplicationState, VersionPurgeStatusType};
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use crate::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use crate::cmd::{REPLICATE_ALL, REPLICATE_METADATA, REPLICATE_NONE, target_reset_header};
use crate::internal::bucket::replication;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;

fn target(arn: &str, status: &replication::StatusType, purge: &VersionPurgeStatusType) -> ReplicatedTargetInfo {
    ReplicatedTargetInfo { arn: arn.to_string(), replication_status: status.clone(), version_purge_status: purge.clone(), ..Default::default() }
}

fn infos(targets: Vec<ReplicatedTargetInfo>) -> ReplicatedInfos {
    ReplicatedInfos { replication_time_stamp: Timestamp::default(), targets }
}

#[test]
fn the_replication_status_of_an_object_is_failed_when_any_target_failed_and_completed_when_all_are() {
    let none = VersionPurgeStatusType::default();
    assert_eq!(infos(Vec::new()).replication_status(), replication::StatusType(String::new()));
    let completed = infos(vec![target("a", &replication::COMPLETED, &none), target("b", &replication::COMPLETED, &none)]);
    assert_eq!(completed.replication_status(), *replication::COMPLETED);
    let pending = infos(vec![target("a", &replication::COMPLETED, &none), target("b", &replication::PENDING, &none)]);
    assert_eq!(pending.replication_status(), *replication::PENDING);
    let failed = infos(vec![target("a", &replication::FAILED, &none), target("b", &replication::COMPLETED, &none)]);
    assert_eq!(failed.replication_status(), *replication::FAILED);
}

#[test]
fn the_internal_status_strings_list_the_named_targets_only() {
    let none = VersionPurgeStatusType::default();
    let mixed = infos(vec![target("arn1", &replication::COMPLETED, &replication::VERSION_PURGE_PENDING), target("", &replication::FAILED, &replication::VERSION_PURGE_FAILED), target("arn2", &replication::PENDING, &none)]);
    assert_eq!(mixed.replication_status_internal(), "arn1=COMPLETED;arn2=PENDING;");
    assert_eq!(mixed.version_purge_status_internal(), "arn1=PENDING;");
}

#[test]
fn the_purge_status_of_an_object_follows_the_same_rule() {
    let status = replication::StatusType::default();
    assert_eq!(infos(Vec::new()).version_purge_status(), replication::VersionPurgeStatusType(String::new()));
    let done = infos(vec![target("a", &status, &replication::VERSION_PURGE_COMPLETE)]);
    assert_eq!(done.version_purge_status(), *replication::VERSION_PURGE_COMPLETE);
    let waiting = infos(vec![target("a", &status, &replication::VERSION_PURGE_COMPLETE), target("b", &status, &replication::VERSION_PURGE_PENDING)]);
    assert_eq!(waiting.version_purge_status(), *replication::VERSION_PURGE_PENDING);
    let failed = infos(vec![target("a", &status, &replication::VERSION_PURGE_FAILED)]);
    assert_eq!(failed.version_purge_status(), *replication::VERSION_PURGE_FAILED);
}

#[test]
fn the_action_is_the_one_of_the_first_target_that_was_not_completed_before() {
    let none = VersionPurgeStatusType::default();
    let mut done_before = target("a", &replication::COMPLETED, &none);
    done_before.prev_replication_status = replication::COMPLETED.clone();
    done_before.replication_action = REPLICATE_METADATA;
    let mut now = target("b", &replication::COMPLETED, &none);
    now.replication_action = REPLICATE_ALL;
    let unnamed = ReplicatedTargetInfo { replication_action: REPLICATE_METADATA, ..Default::default() };
    assert_eq!(infos(vec![unnamed.clone(), done_before.clone(), now]).action().0, REPLICATE_ALL.0);
    assert_eq!(infos(vec![unnamed, done_before]).action().0, REPLICATE_NONE.0);
}

#[test]
fn a_resync_is_reported_when_a_named_target_was_resynced() {
    let none = VersionPurgeStatusType::default();
    let mut resynced = target("a", &replication::PENDING, &none);
    resynced.replication_resynced = true;
    let unnamed = ReplicatedTargetInfo { replication_resynced: true, ..Default::default() };
    assert!(infos(vec![resynced]).replication_resynced());
    assert!(!infos(vec![unnamed, target("b", &replication::PENDING, &none)]).replication_resynced());
}

#[test]
fn the_previous_state_of_a_target_seeds_its_next_replication() {
    let mut state = ReplicationState::default();
    state.targets.insert("arn1".to_string(), replication::FAILED.clone());
    state.purge_targets.insert("arn1".to_string(), replication::VERSION_PURGE_PENDING.clone());
    state.reset_statuses_map.insert("arn1".to_string(), "reset-id".to_string());
    let seeded = state.target_state("arn1");
    assert_eq!(seeded.prev_replication_status, *replication::FAILED);
    assert_eq!(seeded.version_purge_status, *replication::VERSION_PURGE_PENDING);
    assert_eq!(seeded.resync_timestamp, "reset-id");
    assert_eq!(state.target_state("other").prev_replication_status, replication::StatusType::default());
}

#[test]
fn the_state_of_an_object_is_rebuilt_from_what_the_targets_report() {
    let previous = ReplicationState { replicate_decision_str: "decision".to_string(), ..Default::default() };
    let mut resynced = target("arn1", &replication::COMPLETED, &replication::VERSION_PURGE_COMPLETE);
    resynced.resync_timestamp = "stamp".to_string();
    let state = get_replication_state(&infos(vec![resynced, target("arn2", &replication::PENDING, &VersionPurgeStatusType::default())]), &previous, "version");
    assert_eq!(state.replicate_decision_str, "decision");
    assert_eq!(state.replication_status_internal, "arn1=COMPLETED;arn2=PENDING;");
    assert_eq!(state.targets.get("arn2"), Some(&*replication::PENDING));
    assert_eq!(state.version_purge_status_internal, "arn1=COMPLETE;");
    assert_eq!(state.reset_statuses_map.get(&target_reset_header("arn1")).map(String::as_str), Some("stamp"));
    assert!(!state.reset_statuses_map.contains_key(&target_reset_header("arn2")));
}

#[test]
fn a_decision_string_is_parsed_into_the_decisions_per_target() {
    let ctx = Ctx::background();
    let (empty, error) = parse_replicate_decision(&ctx, "bkt", "");
    assert!(error.is_none() && empty.targets_map.is_empty());
    let (decision, error) = parse_replicate_decision(&ctx, "bkt", "arn1=\"true;false;arn1;id1\",,arn2=false;true;arn2;id2");
    assert!(error.is_none(), "{error:?}");
    let first = &decision.targets_map["arn1"];
    assert_eq!((first.replicate, first.synchronous, first.arn.as_str(), first.id.as_str()), (true, false, "arn1", "id1"));
    let second = &decision.targets_map["arn2"];
    assert_eq!((second.replicate, second.synchronous), (false, true));
    for malformed in ["arn1", "arn1=true;false;arn1", "a=b=c"] {
        let (_, error) = parse_replicate_decision(&ctx, "bkt", malformed);
        assert!(s3lite_errkit::has(&error.expect("an error"), &ReplicateDecisionError::InvalidFormat), "{malformed}");
    }
}

#[test]
fn the_size_of_an_object_is_read_from_the_content_range_header() {
    let range = |value: &str| {
        let mut headers = ::http::HeaderMap::new();
        headers.insert(::http::header::CONTENT_RANGE, value.parse().unwrap());
        headers
    };
    assert_eq!(parse_size_from_content_range(&range("bytes 0-9/1234")).unwrap(), 1234);
    assert_eq!(parse_size_from_content_range(&range("bytes 0-9/*")).unwrap(), -1, "a length that is not known yet");
    assert!(parse_size_from_content_range(&::http::HeaderMap::new()).unwrap_err().to_string().contains("not set"));
    assert!(parse_size_from_content_range(&range("items 1")).unwrap_err().to_string().contains("invalid Content-Range"));
    assert!(parse_size_from_content_range(&range("bytes 0-9/99999999999999999999999")).is_err());
}

#[test]
fn the_resync_status_has_a_name_and_the_bucket_status_starts_current() {
    for (status, name) in [(RESYNC_STARTED, "Ongoing"), (RESYNC_COMPLETED, "Completed"), (RESYNC_FAILED, "Failed"), (RESYNC_PENDING, "Pending"), (RESYNC_CANCELED, "Canceled"), (NO_RESYNC, "")] {
        assert_eq!(status.string(), name);
        assert_eq!(status.to_string(), name);
    }
    assert!(RESYNC_STARTED.is_valid() && !NO_RESYNC.is_valid());
    let mut fresh = new_bucket_resync_status("bkt");
    assert_eq!(fresh.version, RESYNC_META_VERSION);
    fresh.targets_map.insert("arn1".to_string(), TargetReplicationResyncStatus { resync_id: "id".to_string(), ..Default::default() });
    let copy = fresh.clone_tgt_stats();
    fresh.targets_map.clear();
    assert_eq!(copy["arn1"].resync_id, "id");
}
