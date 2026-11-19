//! A POST restore from the request to the restored copy, and the requests that must not start one.
use crate::fixture::{Node, TIER, eventually, payload};
use s3lite_ctx::Ctx;
use s3lite_errkit::find;
use s3lite_ports::cmd::{ObjectLayer, ObjectOptions};
use s3lite_types::cmd::{IncompleteBody, InvalidObjectState, ObjectNotFound, RestoreError};
use std::sync::atomic::Ordering;

#[tokio::test(flavor = "multi_thread")]
async fn a_restore_rehydrates_a_transitioned_object() {
    let node = Node::start("restore-flow").await;
    let data = payload(300_000);
    node.transitioned("big.bin", &data).await;
    node.restore("big.bin", 2).await.expect("restore");
    let info = node.info("big.bin").await;
    assert!(!info.restore_ongoing);
    assert!(info.restore_expires.unix_nanos() > s3lite_time::Timestamp::now().unix_nanos());
    assert_eq!(info.transitioned_object.tier, TIER);
    assert_eq!(node.read_all("big.bin").await, data);
    assert!(node.tier.gets.load(Ordering::SeqCst) >= 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_small_object_that_lived_inline_is_restored_to_data_files() {
    let node = Node::start("restore-inline").await;
    let data = payload(100);
    node.transitioned("small.txt", &data).await;
    node.restore("small.txt", 1).await.expect("restore");
    assert_eq!(node.read_all("small.txt").await, data);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_post_marks_the_version_ongoing_until_the_restore_completes() {
    let node = Node::start("restore-post").await;
    node.transitioned("o", &payload(5000)).await;
    let (status, posted) = node.post("o", 3).await.expect("post");
    assert!(status.obj_info.restore_ongoing);
    assert!(status.attempt.is_some() && status.owner.is_some());
    assert!(node.info("o").await.restore_ongoing);
    node.rehydrate("o", &status, &posted).await.expect("restore");
    assert!(!node.info("o").await.restore_ongoing);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_post_while_a_restore_runs_is_refused_as_in_progress() {
    let node = Node::start("restore-busy").await;
    node.transitioned("o", &payload(5000)).await;
    let (first, posted) = node.post("o", 1).await.expect("first post");
    let error = node.post("o", 1).await.err().expect("second post");
    assert!(s3lite_errkit::has(&error, &RestoreError::RestoreInProgress), "{error:#}");
    node.rehydrate("o", &first, &posted).await.expect("restore");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_post_on_a_restored_copy_renews_its_expiry_without_a_new_attempt() {
    let node = Node::start("restore-renew").await;
    node.transitioned("o", &payload(5000)).await;
    node.restore("o", 1).await.expect("restore");
    let first_expiry = node.info("o").await.restore_expires.unix_nanos();
    let (status, _) = node.post("o", 9).await.expect("post");
    assert!(status.attempt.is_none() && status.owner.is_none());
    assert!(node.info("o").await.restore_expires.unix_nanos() > first_expiry);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_transitioned_version_can_be_posted() {
    let node = Node::start("restore-hot").await;
    let hot = node.server.put_object(crate::fixture::BUCKET, "hot", b"x").await;
    let request = std::sync::Arc::new(s3lite_types::reloc::ilm::RestoreObjectRequest { days: 1, ..Default::default() });
    let mut options = ObjectOptions::default();
    options.transition.restore_request = Some(request);
    let object = s3lite_ports::cmd::ObjectRef::new(crate::fixture::BUCKET, "hot");
    let error = node.objects().restore_request(&Ctx::background(), object, options, hot).await.err().expect("refused");
    assert!(find::<_, InvalidObjectState>(&error).is_some(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_download_clears_the_marker_so_that_a_later_post_can_restore() {
    let node = Node::start("restore-tier-down").await;
    let data = payload(70_000);
    node.transitioned("o", &data).await;
    node.tier.fail_get.store(true, Ordering::SeqCst);
    let error = node.restore("o", 1).await.expect_err("tier is down");
    assert!(error.to_string().contains("tier is down"), "{error:#}");
    eventually("the marker is cleared", || async { !node.info("o").await.restore_ongoing }).await;
    node.tier.fail_get.store(false, Ordering::SeqCst);
    node.restore("o", 1).await.expect("restore after the tier is back");
    assert_eq!(node.read_all("o").await, data);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tier_that_lost_the_object_fails_the_restore_and_leaves_the_version_transitioned() {
    let node = Node::start("restore-tier-lost").await;
    node.transitioned("o", &payload(70_000)).await;
    node.tier.forget_everything();
    let error = node.restore("o", 1).await.expect_err("object is gone from the tier");
    assert!(find::<_, ObjectNotFound>(&error).is_some(), "{error:#}");
    eventually("the marker is cleared", || async { !node.info("o").await.restore_ongoing }).await;
    assert_eq!(node.info("o").await.transitioned_object.status, "complete");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tier_copy_longer_than_the_parts_is_refused() {
    let node = Node::start("restore-tier-long").await;
    node.transitioned("o", &payload(70_000)).await;
    node.tier.extra_bytes.store(5, Ordering::SeqCst);
    let error = node.restore("o", 1).await.expect_err("trailing bytes");
    assert!(find::<_, InvalidObjectState>(&error).is_some(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tier_copy_shorter_than_the_parts_is_an_incomplete_body() {
    let node = Node::start("restore-tier-short").await;
    node.transitioned("o", &payload(70_000)).await;
    node.tier.cut_bytes.store(10, Ordering::SeqCst);
    let error = node.restore("o", 1).await.expect_err("missing bytes");
    assert!(find::<_, IncompleteBody>(&error).is_some(), "{error:#}");
}
