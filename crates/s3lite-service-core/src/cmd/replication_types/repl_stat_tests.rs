use super::*;
use anyhow::anyhow;
use std::sync::Arc;

#[test]
fn resync_status_labels_match_the_values_reported_to_administrators() {
    for (status, label) in [
        (NO_RESYNC, ""),
        (RESYNC_PENDING, "Pending"),
        (RESYNC_STARTED, "Ongoing"),
        (RESYNC_COMPLETED, "Completed"),
        (RESYNC_FAILED, "Failed"),
        (RESYNC_CANCELED, "Canceled"),
    ] {
        assert_eq!(status.to_string(), label);
        assert_eq!(status.is_valid(), !label.is_empty());
    }
}

fn target(op_type: replication::Type, secure: bool) -> ReplicatedTargetInfo {
    ReplicatedTargetInfo { arn: "arn:target".into(), size: 7, duration: Duration::from_secs(3), op_type, endpoint: "host:9000".into(), secure, err: Some(Arc::new(anyhow!("it failed"))), ..Default::default() }
}

fn counted(target: &ReplicatedTargetInfo, status: replication::StatusType, prev: replication::StatusType) -> Option<ReplStat> {
    let stat = ReplStat::of_change(target, status, prev);
    (!stat.arn.is_empty()).then_some(stat)
}

#[test]
fn a_change_of_status_counts_for_the_kinds_of_replication_it_means_something_for() {
    let (pending, completed, failed, replica, none) = (|| replication::PENDING.clone(), || replication::COMPLETED.clone(), || replication::FAILED.clone(), || replication::REPLICA.clone(), replication::StatusType::default);
    let data = target(replication::OBJECT_REPLICATION_TYPE, true);
    let marker = target(replication::DELETE_REPLICATION_TYPE, true);

    let started = counted(&data, pending(), failed()).expect("a target that starts again is pending");
    assert!(started.pending && !started.completed && !started.failed);
    assert_eq!((started.transfer_size, started.transfer_duration, started.endpoint.as_str(), started.secure), (7, Duration::ZERO, "host:9000", true));
    assert!(counted(&data, pending(), pending()).is_none(), "a target that was pending is counted already");
    assert!(counted(&marker, pending(), failed()).is_none() && counted(&marker, completed(), pending()).is_none() && counted(&marker, failed(), pending()).is_none());

    let done = counted(&data, completed(), pending()).expect("a completed copy");
    assert!(done.completed && done.err.is_none());
    assert_eq!(done.transfer_duration, Duration::from_secs(3));

    let lost = counted(&data, failed(), pending()).expect("a copy that failed after it was pending");
    assert!(lost.failed && lost.err.is_some());
    assert!(counted(&data, failed(), completed()).is_none(), "a failure that was no pending copy is not counted");

    let copy = counted(&data, replica(), none()).expect("a replica of an object");
    assert_eq!((copy.endpoint.as_str(), copy.secure, copy.transfer_duration), ("", false, Duration::ZERO));
    assert!(counted(&target(replication::HEAL_REPLICATION_TYPE, false), replica(), none()).is_none());
    assert!(counted(&data, none(), none()).is_none(), "a status of no kind counts for nothing");
}

#[test]
fn the_endpoint_of_a_target_has_the_scheme_it_is_reached_with() {
    assert_eq!(ReplStat { endpoint: "host:9000".into(), secure: true, ..Default::default() }.endpoint(), "https://host:9000");
    assert_eq!(ReplStat { endpoint: "host:9000".into(), ..Default::default() }.endpoint(), "http://host:9000");
}

#[test]
fn copying_replication_stats_preserves_the_transfer_and_failure_diagnostic() {
    let target = target(replication::OBJECT_REPLICATION_TYPE, true);
    let failed = ReplStat::of_change(&target, replication::FAILED.clone(), replication::PENDING.clone());
    let snapshot = failed.clone();
    assert!(snapshot.failed && !snapshot.pending && !snapshot.completed);
    assert_eq!(snapshot.arn, target.arn);
    assert_eq!(snapshot.transfer_size, target.size);
    assert_eq!(snapshot.transfer_duration, target.duration);
    assert_eq!(snapshot.endpoint(), "https://host:9000");
    assert_eq!(snapshot.err.unwrap().to_string(), "it failed");

    let complete = ReplStat::of_change(&target, replication::COMPLETED.clone(), replication::PENDING.clone());
    assert!(complete.clone().err.is_none());
}

#[test]
fn no_target_stats_exist_until_the_replication_destination_is_known() {
    assert!(ReplicatedTargetInfo::default().empty());
    let target = target(replication::OBJECT_REPLICATION_TYPE, true);
    assert!(!target.empty());
}
