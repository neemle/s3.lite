//! Versions whose drives disagree on the restore status, as a failed status write leaves them.
use crate::fixture::{Node, eventually, has_restored_copy, payload};
use s3lite_errkit::has;
use s3lite_ports::cmd::{ObjectOptions, RestoreRequestStatus};
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_types::cmd::RestoreError;
use s3lite_types::domain::types::ErasureError;
use std::time::Duration;

/// A POST that went through on all drives and a download that fails; the cleanup of the marker succeeds on the drives
/// of `cleared` only and cannot put the marker back. The drives of `cleared` then hold no marker, the others do.
async fn leave_marker_on_some_drives(node: &Node, cleared: &[usize]) -> (RestoreRequestStatus, ObjectOptions) {
    *node.server.app.ilm.restore_recovery_delays.write() = vec![Duration::from_secs(3600)];
    let (status, posted) = node.post("o", 1).await.expect("post");
    let writes_before = node.faults.calls(Op::WriteMetadata);
    node.tier.fail_get.store(true, std::sync::atomic::Ordering::SeqCst);
    for drive in 0..4 {
        let rule = Rule::failing(Op::WriteMetadata, drive);
        node.faults.inject(if cleared.contains(&drive) { rule.after(1) } else { rule });
    }
    node.rehydrate("o", &status, &posted).await.expect_err("the tier is down");
    eventually("the cleanup wrote and failed to put back", || async { node.faults.calls(Op::WriteMetadata) >= writes_before + 8 }).await;
    node.faults.clear();
    node.tier.fail_get.store(false, std::sync::atomic::Ordering::SeqCst);
    (status, posted)
}

async fn node_with_object(tag: &str) -> (Node, Vec<u8>) {
    let node = Node::start(tag).await;
    let data = payload(200_000);
    node.transitioned("o", &data).await;
    (node, data)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_attempt_whose_marker_only_some_drives_hold_still_restores_the_version() {
    let (node, data) = node_with_object("splits-resume").await;
    let (status, posted) = leave_marker_on_some_drives(&node, &[2, 3]).await;
    node.rehydrate("o", &status, &posted).await.expect("the marker of the attempt is the only one");
    assert!(has_restored_copy(&node.info("o").await));
    assert_eq!(node.read_all("o").await, data);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_later_post_takes_over_a_version_whose_drives_disagree_on_the_marker() {
    let (node, data) = node_with_object("splits-takeover").await;
    let (first, first_posted) = leave_marker_on_some_drives(&node, &[2, 3]).await;
    let (second, second_posted) = node.post("o", 2).await.expect("the second post resolves the disagreement");
    let error = node.rehydrate("o", &first, &first_posted).await.expect_err("superseded");
    assert!(has(&error, &RestoreError::RestoreSuperseded), "{error:#}");
    node.rehydrate("o", &second, &second_posted).await.expect("the second attempt restores");
    assert_eq!(node.read_all("o").await, data);
}

#[tokio::test(flavor = "multi_thread")]
async fn heal_waits_while_no_marker_state_has_a_quorum_of_the_drives() {
    let (node, _) = node_with_object("splits-heal-waits").await;
    leave_marker_on_some_drives(&node, &[2, 3]).await;
    let error = node.heal("o").await.expect("heal waits");
    assert!(has(&error, &ErasureError::ReadQuorum), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn heal_goes_on_when_a_quorum_of_the_drives_holds_the_marker() {
    let (node, _) = node_with_object("splits-heal-goes-on").await;
    leave_marker_on_some_drives(&node, &[0]).await;
    assert!(node.heal("o").await.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_status_write_puts_the_marker_back_where_it_can() {
    let (node, _) = node_with_object("splits-put-back").await;
    node.faults.inject(Rule::failing(Op::WriteMetadata, 0).times(1));
    node.faults.inject(Rule::failing(Op::WriteMetadata, 1).times(1));
    node.post("o", 1).await.err().expect("a write quorum is missing");
    node.faults.clear();
    assert!(!node.info("o").await.restore_ongoing, "the put-back restored the version as the drives held it");
    node.restore("o", 1).await.expect("the version is restorable");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_post_that_waits_for_a_restore_sees_the_marker_that_only_some_drives_hold() {
    let (node, _) = node_with_object("splits-in-progress").await;
    leave_marker_on_some_drives(&node, &[2, 3]).await;
    let held = node.hold(crate::fixture::BUCKET, "restore/restore-bucket/o/null", true).await;
    let error = node.post("o", 1).await.err().expect("a restore is running");
    assert!(has(&error, &RestoreError::RestoreInProgress), "{error:#}");
    held.release();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_marker_of_a_failed_restore_is_cleared_by_a_later_retry() {
    let (node, _) = node_with_object("splits-retry-clears").await;
    *node.server.app.ilm.restore_recovery_delays.write() = vec![Duration::from_millis(50); 20];
    let (status, posted) = node.post("o", 1).await.expect("post");
    node.tier.fail_get.store(true, std::sync::atomic::Ordering::SeqCst);
    for drive in 0..4 {
        node.faults.inject(Rule::failing(Op::WriteMetadata, drive).times(2));
    }
    node.rehydrate("o", &status, &posted).await.expect_err("the tier is down");
    eventually("a retry clears the marker", || async { node.try_info("o").await.is_some_and(|info| !info.restore_ongoing) }).await;
}
