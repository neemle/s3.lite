use s3lite_types::reloc::replication::{
ReplicateDecision, ReplicateTargetDecision, ReplicationState, ResyncDecision,
ResyncTargetDecision, VersionPurgeStatusType, equals, get_composite_replication_status,
get_composite_version_purge_status, new_replicate_target_decision, replication_statuses_map,
version_purge_statuses_map,
};
use s3lite_bucket_rules::internal::bucket::replication as status;
use s3lite_time::Timestamp;
use std::collections::HashMap;

fn decision(arn: &str, replicate: bool, synchronous: bool) -> ReplicateTargetDecision {
    new_replicate_target_decision(arn, replicate, synchronous)
}

#[test]
fn header_names_match_whatever_the_case() {
    assert!(equals("X-Amz-Meta-Key", &["other", "x-amz-meta-key"]));
    assert!(!equals("x", &["y", "z"]));
    assert!(!equals("x", &[]));
}

#[test]
fn a_replication_decision_names_the_targets_that_replicate() {
    let mut decisions = ReplicateDecision::default();
    assert!(!decisions.replicate_any());
    assert!(!decisions.synchronous());
    assert_eq!(decisions.string(), "");
    assert_eq!(decisions.pending_status(), "");
    decisions.set(decision("arn:one", false, false));
    assert!(!decisions.replicate_any());
    assert!(!decisions.synchronous());
    assert_eq!(decisions.pending_status(), "", "a target that does not replicate is not pending");
}

#[test]
fn a_replication_decision_is_synchronous_when_one_target_is() {
    let mut decisions = ReplicateDecision::default();
    decisions.set(decision("arn:one", false, false));
    decisions.set(decision("arn:two", true, false));
    assert!(decisions.replicate_any());
    assert!(!decisions.synchronous());
    decisions.set(decision("arn:three", true, true));
    assert!(decisions.synchronous());
    assert_eq!(decisions.targets_map.len(), 3);
    assert_eq!(decisions.targets_map["arn:two"].string(), "true;false;arn:two;");
    assert!(decisions.string().contains("arn:three=true;true;arn:three;"));
    assert!(decisions.pending_status().contains("arn:two=PENDING;"));
}

#[test]
fn a_resync_decision_asks_per_target() {
    let none = ResyncDecision::default();
    assert!(none.empty());
    assert!(!none.must_resync());
    assert!(!none.must_resync_target("arn"));
    let mut targets = HashMap::new();
    targets.insert("arn:yes".to_string(), ResyncTargetDecision { replicate: true, ..Default::default() });
    targets.insert("arn:no".to_string(), ResyncTargetDecision::default());
    let some = ResyncDecision { targets: Some(targets) };
    assert!(!some.empty());
    assert!(some.must_resync());
    assert!(some.must_resync_target("arn:yes"));
    assert!(!some.must_resync_target("arn:no"));
    assert!(!some.must_resync_target("arn:unknown"));
    assert!(!ResyncDecision { targets: Some(HashMap::new()) }.must_resync());
}

#[test]
fn statuses_are_read_from_the_internal_text() {
    let map = replication_statuses_map("arn:one=COMPLETED;arn:two=PENDING;");
    assert_eq!(map.len(), 2);
    assert_eq!(map["arn:one"].0, "COMPLETED");
    assert_eq!(map["arn:two"].0, "PENDING");
    assert!(replication_statuses_map("").is_empty());
    let purge = version_purge_statuses_map("arn:one=COMPLETE;");
    assert_eq!(purge["arn:one"].0, "COMPLETE");
    assert!(version_purge_statuses_map("no pairs here").is_empty());
}

#[test]
fn the_overall_status_is_failed_pending_or_completed() {
    let of = |pairs: &[(&str, &str)]| -> HashMap<String, status::StatusType> {
        pairs.iter().map(|(arn, value)| (arn.to_string(), status::StatusType(value.to_string()))).collect()
    };
    assert_eq!(get_composite_replication_status(&HashMap::new()).0, "");
    assert_eq!(get_composite_replication_status(&of(&[("a", "COMPLETED"), ("b", "COMPLETED")])), *status::COMPLETED);
    assert_eq!(get_composite_replication_status(&of(&[("a", "COMPLETED"), ("b", "PENDING")])), *status::PENDING);
    assert_eq!(get_composite_replication_status(&of(&[("a", "COMPLETED"), ("b", "FAILED")])), *status::FAILED);

    let purge = |pairs: &[(&str, &str)]| -> HashMap<String, VersionPurgeStatusType> {
        pairs.iter().map(|(arn, value)| (arn.to_string(), status::VersionPurgeStatusType(value.to_string()))).collect()
    };
    assert_eq!(get_composite_version_purge_status(&HashMap::new()).0, "");
    assert_eq!(get_composite_version_purge_status(&purge(&[("a", "COMPLETE")])), *status::VERSION_PURGE_COMPLETE);
    assert_eq!(get_composite_version_purge_status(&purge(&[("a", "COMPLETE"), ("b", "PENDING")])), *status::VERSION_PURGE_PENDING);
    assert_eq!(get_composite_version_purge_status(&purge(&[("a", "FAILED"), ("b", "COMPLETE")])), *status::VERSION_PURGE_FAILED);
}

#[test]
fn the_status_of_an_object_comes_from_its_targets_or_its_replica_mark() {
    let mut state = ReplicationState::default();
    assert_eq!(state.composite_replication_status().0, "");
    state.replica_status = status::StatusType("REPLICA".into());
    assert_eq!(state.composite_replication_status().0, "REPLICA", "no replication activity: the replica status");

    state.replication_status_internal = "COMPLETED".into();
    assert_eq!(state.composite_replication_status(), *status::COMPLETED, "the legacy single status");

    state.replication_status_internal = "arn:one=COMPLETED;".into();
    state.targets.insert("arn:one".into(), status::COMPLETED.clone());
    assert_eq!(state.composite_replication_status(), *status::COMPLETED, "no replica mark");
    state.replica_time_stamp = Timestamp::from_secs_nanos(2_000, 0);
    state.replication_time_stamp = Timestamp::from_secs_nanos(1_000, 0);
    assert_eq!(state.composite_replication_status().0, "REPLICA", "the replica mark is newer than the replication");
    state.replication_time_stamp = Timestamp::from_secs_nanos(3_000, 0);
    assert_eq!(state.composite_replication_status(), *status::COMPLETED);
    state.replica_time_stamp = Timestamp::epoch();
    assert_eq!(state.composite_replication_status(), *status::COMPLETED, "the epoch is no replica mark");
    state.targets.insert("arn:two".into(), status::PENDING.clone());
    state.replica_time_stamp = Timestamp::from_secs_nanos(9_000, 0);
    assert_eq!(state.composite_replication_status(), *status::PENDING, "only a fully completed object turns into a replica");
}

#[test]
fn the_purge_status_of_an_object_comes_from_its_targets_or_its_legacy_value() {
    let mut state = ReplicationState::default();
    assert_eq!(state.composite_version_purge_status().0, "");
    state.version_purge_status_internal = "PENDING".into();
    assert_eq!(state.composite_version_purge_status(), *status::VERSION_PURGE_PENDING);
    state.version_purge_status_internal = "COMPLETE".into();
    assert_eq!(state.composite_version_purge_status(), *status::VERSION_PURGE_COMPLETE);
    state.version_purge_status_internal = "FAILED".into();
    assert_eq!(state.composite_version_purge_status(), *status::VERSION_PURGE_FAILED);
    state.version_purge_status_internal = "arn:one=COMPLETE;".into();
    state.purge_targets.insert("arn:one".into(), status::VERSION_PURGE_COMPLETE.clone());
    assert_eq!(state.composite_version_purge_status(), *status::VERSION_PURGE_COMPLETE);
}
