//! More ways into a restore: other locks, other pools, drives that cannot be read, restores over restored copies.
use crate::fixture::{BUCKET, Node, eventually, has_restored_copy, payload};
use s3lite_ctx::Ctx;
use s3lite_errkit::{find, has};
use s3lite_ports::cmd::{ObjectLayer, ObjectOptions, ObjectRef};
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_types::cmd::{MethodNotAllowed, OperationTimedOut, RestoreError};
use std::sync::Arc;
use std::time::Duration;

async fn node_with_object(tag: &str) -> (Node, Vec<u8>) {
    let node = Node::start(tag).await;
    let data = payload(200_000);
    node.transitioned("o", &data).await;
    (node, data)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_direct_restore_needs_a_restore_request() {
    let (node, _) = node_with_object("misc-no-request").await;
    let error = node.objects().restore_transitioned_object(&Ctx::background(), BUCKET, "o", ObjectOptions::default()).await.expect_err("no request");
    assert!(error.to_string().contains("nvalid"), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_post_that_cannot_get_the_restore_lock_in_time_times_out_when_no_restore_is_running() {
    let (node, _) = node_with_object("misc-lock-held").await;
    let held = node.hold(BUCKET, "restore/restore-bucket/o/null", true).await;
    let error = node.post("o", 1).await.err().expect("the lock is taken");
    assert!(find::<_, OperationTimedOut>(&error).is_some(), "{error:#}");
    held.release();
    node.restore("o", 1).await.expect("the lock is free again");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_post_that_cannot_tell_whether_a_restore_runs_reports_why() {
    let (node, _) = node_with_object("misc-lock-held-unreadable").await;
    let target = node.info("o").await;
    let held = node.hold(BUCKET, "restore/restore-bucket/o/null", true).await;
    for drive in 0..3 {
        node.faults.inject(Rule::failing(Op::ReadXl, drive));
    }
    let mut options = ObjectOptions::default();
    options.transition.restore_request = Some(Arc::new(Default::default()));
    let error = node.objects().restore_request(&Ctx::background(), ObjectRef::new(BUCKET, "o"), options, target).await.err().expect("neither lock nor drives");
    assert!(!has(&error, &RestoreError::RestoreInProgress), "{error:#}");
    held.release();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restore_over_several_pools_finds_the_pool_of_the_version() {
    let node = Node::start_pools("misc-pools", 2).await;
    let data = payload(200_000);
    node.transitioned("o", &data).await;
    node.restore("o", 1).await.expect("restore");
    assert_eq!(node.read_all("o").await, data);
    let (first, posted) = node.post("o", 2).await.expect("renewal");
    assert!(first.attempt.is_none() && posted.transition.restore_expiry.unix_nanos() > 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_post_over_several_pools_finds_the_restore_that_runs_in_the_second_pool() {
    let node = Node::start_pools("misc-pools-second", 2).await;
    let object = node.transitioned_in_pool(1).await;
    let (first, posted) = node.post(&object, 1).await.expect("first post");
    let error = node.post(&object, 1).await.err().expect("busy");
    assert!(has(&error, &RestoreError::RestoreInProgress), "{error:#}");
    node.rehydrate(&object, &first, &posted).await.expect("restore");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_post_over_several_pools_is_told_that_a_restore_runs() {
    let node = Node::start_pools("misc-pools-busy", 2).await;
    node.transitioned("o", &payload(70_000)).await;
    let (first, posted) = node.post("o", 1).await.expect("first post");
    let error = node.post("o", 1).await.err().expect("busy");
    assert!(has(&error, &RestoreError::RestoreInProgress), "{error:#}");
    node.rehydrate("o", &first, &posted).await.expect("restore");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_direct_restore_takes_over_the_request_fields_of_an_earlier_post() {
    let (node, data) = node_with_object("misc-direct-after-post").await;
    let (status, _) = node.post("o", 5).await.expect("post");
    status.owner.as_ref().expect("owner").release();
    node.restore_directly("o", "", 5).await.expect("direct restore");
    assert_eq!(node.read_all("o").await, data);
    assert!(has_restored_copy(&node.info("o").await));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_restore_replaces_the_data_of_the_restored_copy() {
    let (node, data) = node_with_object("misc-restore-again").await;
    node.restore("o", 1).await.expect("first restore");
    node.restore_directly("o", "", 2).await.expect("second restore replaces the first copy");
    assert_eq!(node.read_all("o").await, data);
}

#[tokio::test(flavor = "multi_thread")]
async fn drives_that_disagree_on_the_replaced_data_directory_keep_it() {
    let (node, data) = node_with_object("misc-restore-again-partial").await;
    node.faults.inject(Rule::failing(Op::RenameData, 0));
    node.restore("o", 1).await.expect("first restore on three drives");
    node.faults.clear();
    node.restore_directly("o", "", 2).await.expect("second restore");
    assert_eq!(node.read_all("o").await, data);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_marker_cannot_be_posted() {
    let node = Node::start_versioned("misc-marker").await;
    node.transitioned("o", &payload(70_000)).await;
    let marker = node.objects().delete_object(&Ctx::background(), BUCKET, "o", ObjectOptions { versioned: true, ..Default::default() }).await.expect("marker");
    let target = s3lite_types::cmd::ObjectInfo { version_id: marker.version_id.clone(), delete_marker: true, ..Default::default() };
    let mut options = ObjectOptions { version_id: marker.version_id.clone(), versioned: true, ..Default::default() };
    options.transition.restore_request = Some(Arc::new(Default::default()));
    let error = node.objects().restore_request(&Ctx::background(), ObjectRef::new(BUCKET, "o"), options, target).await.err().expect("a marker");
    assert!(find::<_, MethodNotAllowed>(&error).is_some(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_restore_leaves_a_replacement_of_the_version_alone() {
    let (node, _) = node_with_object("misc-replaced-and-failed").await;
    let objects = node.objects();
    *node.tier.on_get.lock() = Some(Arc::new(move || {
        let objects = objects.clone();
        Box::pin(async move {
            let body = s3lite_testkit::services_server::reader_of(b"replacement");
            objects.put_object(&Ctx::background(), ObjectRef::new(BUCKET, "o"), body, ObjectOptions::default()).await.expect("replace");
        })
    }));
    node.tier.fail_get.store(true, std::sync::atomic::Ordering::SeqCst);
    node.restore("o", 1).await.expect_err("the tier is down");
    tokio::time::sleep(Duration::from_millis(500)).await;
    let info = node.info("o").await;
    assert!(!info.restore_ongoing && info.transitioned_object.status.is_empty());
    assert_eq!(node.read_all("o").await, b"replacement");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restore_whose_version_cannot_be_read_gives_up_clearing_its_marker_after_its_schedule() {
    let (node, data) = node_with_object("misc-unreadable").await;
    *node.server.app.ilm.restore_recovery_delays.write() = vec![Duration::from_millis(20); 3];
    let (status, posted) = node.post("o", 1).await.expect("post");
    for drive in 0..3 {
        node.faults.inject(Rule::failing(Op::ReadXl, drive));
    }
    node.rehydrate("o", &status, &posted).await.expect_err("the drives cannot be read");
    let calls = || node.faults.calls(Op::ReadXl);
    eventually("the retries are over", || async {
        let before = calls();
        tokio::time::sleep(Duration::from_millis(300)).await;
        calls() == before
    })
    .await;
    node.faults.clear();
    assert!(node.info("o").await.restore_ongoing, "the marker stays for a later post");
    node.restore("o", 1).await.expect("a later post takes the marker over");
    assert_eq!(node.read_all("o").await, data);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_direct_restore_of_a_version_that_cannot_be_read_fails_with_the_reason() {
    let (node, _) = node_with_object("misc-unreadable-direct").await;
    for drive in 0..3 {
        node.faults.inject(Rule::failing(Op::ReadXl, drive));
    }
    let error = node.restore_directly("o", "", 1).await.expect_err("the drives cannot be read");
    assert!(!error.to_string().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_a_drive_lost_is_restored_on_the_other_drives() {
    let (node, data) = node_with_object("misc-lost-on-a-drive").await;
    let paths = node.server.app.cells.rt.endpoints.read().local_disks_paths();
    std::fs::remove_dir_all(std::path::Path::new(&paths[1]).join(BUCKET).join("o")).expect("the object is gone from one drive");
    node.restore("o", 1).await.expect("restore on the three drives that hold the version");
    assert_eq!(node.read_all("o").await, data);
}
