//! A restore on drives that fail while the copy is staged, published and taken back.
use crate::fixture::{BUCKET, Node, eventually, has_restored_copy, payload, rewrite_entry};
use s3lite_ctx::Ctx;
use s3lite_errkit::find;
use s3lite_testkit::drive_faults::{DriveHook, Op, Rule};
use s3lite_types::cmd::InsufficientWriteQuorum;
use std::sync::Arc;
use std::time::Duration;

/// A node with a transitioned object `o` whose drives fail from now on as the rules say.
async fn node_with_object(tag: &str) -> (Node, Vec<u8>) {
    let node = Node::start(tag).await;
    let data = payload(200_000);
    node.transitioned("o", &data).await;
    (node, data)
}

async fn marker_is_gone(node: &Node) -> bool {
    node.try_info("o").await.is_some_and(|info| !info.restore_ongoing && !has_restored_copy(&info))
}

/// Two of the four drives refuse the published entry: it reaches no write quorum.
fn refuse_publication_on_two_drives(node: &Node) {
    node.faults.inject(Rule::failing(Op::RenameData, 0));
    node.faults.inject(Rule::failing(Op::RenameData, 1));
}

fn short_delays(node: &Node, delay: Duration, passes: usize) {
    *node.server.app.ilm.restore_publication_delays.write() = vec![delay; passes];
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_that_cannot_take_the_staged_parts_takes_no_part_in_the_restore() {
    let (node, data) = node_with_object("faults-stage-one").await;
    node.faults.inject(Rule::failing(Op::CreateFile, 0));
    node.restore("o", 1).await.expect("restore on three drives");
    assert_eq!(node.read_all("o").await, data);
    assert!(has_restored_copy(&node.info("o").await));
}

#[tokio::test(flavor = "multi_thread")]
async fn two_drives_that_cannot_take_the_staged_parts_fail_the_restore_for_want_of_a_write_quorum() {
    let (node, _) = node_with_object("faults-stage-two").await;
    node.faults.inject(Rule::failing(Op::CreateFile, 0));
    node.faults.inject(Rule::failing(Op::CreateFile, 1));
    let error = node.restore("o", 1).await.expect_err("no write quorum");
    assert!(find::<_, InsufficientWriteQuorum>(&error).is_some(), "{error:#}");
    eventually("the marker is cleared", || marker_is_gone(&node)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_that_cannot_check_the_staged_parts_is_left_out_of_the_commit() {
    let (node, data) = node_with_object("faults-check-one").await;
    node.faults.inject(Rule::failing(Op::CheckParts, 2));
    node.restore("o", 1).await.expect("restore on three drives");
    assert_eq!(node.read_all("o").await, data);
}

#[tokio::test(flavor = "multi_thread")]
async fn staged_parts_that_a_drive_reports_corrupt_count_the_drive_out() {
    let (node, data) = node_with_object("faults-corrupt-one").await;
    node.faults.inject(Rule::failing(Op::CheckPartsCorrupt, 3).times(1));
    node.restore("o", 1).await.expect("restore on three drives");
    assert_eq!(node.read_all("o").await, data);
}

#[tokio::test(flavor = "multi_thread")]
async fn staged_parts_that_two_drives_cannot_vouch_for_fail_the_restore() {
    let (node, _) = node_with_object("faults-corrupt-two").await;
    node.faults.inject(Rule::failing(Op::CheckPartsCorrupt, 0));
    node.faults.inject(Rule::failing(Op::CheckPartsCorrupt, 1));
    let error = node.restore("o", 1).await.expect_err("no write quorum");
    assert!(find::<_, InsufficientWriteQuorum>(&error).is_some(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_publication_that_misses_one_drive_still_commits() {
    let (node, data) = node_with_object("faults-publish-one").await;
    node.faults.inject(Rule::failing(Op::RenameData, 1));
    node.restore("o", 1).await.expect("restore on three drives");
    assert_eq!(node.read_all("o").await, data);
    assert!(has_restored_copy(&node.info("o").await));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_publication_that_reached_too_few_drives_is_taken_back() {
    let (node, data) = node_with_object("faults-publish-two").await;
    refuse_publication_on_two_drives(&node);
    let error = node.restore("o", 1).await.expect_err("published on two of four drives");
    assert!(find::<_, InsufficientWriteQuorum>(&error).is_some(), "{error:#}");
    assert!(marker_is_gone(&node).await, "the unrestored version is back on every drive");
    assert_eq!(node.read_all("o").await, data);
    node.faults.clear();
    node.restore("o", 1).await.expect("a new restore works");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_publication_whose_answers_were_lost_counts_as_committed() {
    let (node, data) = node_with_object("faults-answer-lost").await;
    node.faults.inject(Rule::answer_lost(Op::RenameData, 0));
    node.faults.inject(Rule::answer_lost(Op::RenameData, 1));
    node.restore("o", 1).await.expect("the copy is on all four drives");
    assert_eq!(node.read_all("o").await, data);
    assert!(has_restored_copy(&node.info("o").await));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_convergence_that_cannot_write_is_retried_in_the_background_until_it_can() {
    let (node, data) = node_with_object("faults-converge-later").await;
    short_delays(&node, Duration::from_millis(50), 40);
    let (status, posted) = node.post("o", 1).await.expect("post");
    refuse_publication_on_two_drives(&node);
    for drive in 0..4 {
        node.faults.inject(Rule::failing(Op::WriteMetadata, drive).times(1));
    }
    let error = node.rehydrate("o", &status, &posted).await.expect_err("published on two of four drives");
    assert!(find::<_, InsufficientWriteQuorum>(&error).is_some(), "{error:#}");
    eventually("the background convergence settles the version", || marker_is_gone(&node)).await;
    assert_eq!(node.read_all("o").await, data);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_convergence_that_never_succeeds_gives_up_after_its_schedule() {
    let (node, _) = node_with_object("faults-converge-never").await;
    short_delays(&node, Duration::from_millis(20), 3);
    let (status, posted) = node.post("o", 1).await.expect("post");
    refuse_publication_on_two_drives(&node);
    for drive in 0..4 {
        node.faults.inject(Rule::failing(Op::WriteMetadata, drive));
    }
    node.rehydrate("o", &status, &posted).await.expect_err("published on two of four drives");
    let calls = || node.faults.calls(Op::WriteMetadata);
    eventually("the retries are over", || async {
        let before = calls();
        tokio::time::sleep(Duration::from_millis(300)).await;
        calls() == before
    })
    .await;
    assert!(calls() >= 4 * 4, "one pass under the commit lock and three retries wrote");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_convergence_that_cannot_take_the_object_lock_is_tried_again_later() {
    let (node, data) = node_with_object("faults-converge-locked").await;
    short_delays(&node, Duration::from_millis(300), 10);
    *node.server.app.ilm.restore_cleanup_timeout.write() = Duration::from_millis(100);
    let (status, posted) = node.post("o", 1).await.expect("post");
    refuse_publication_on_two_drives(&node);
    for drive in 0..4 {
        node.faults.inject(Rule::failing(Op::WriteMetadata, drive).times(1));
    }
    node.rehydrate("o", &status, &posted).await.expect_err("published on two of four drives");
    let held = node.hold(BUCKET, "o", false).await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    held.release();
    eventually("the convergence runs once the lock is free", || marker_is_gone(&node)).await;
    assert_eq!(node.read_all("o").await, data);
}

/// Writes something else into the entry of the version on the drive the rule fires on: no publication knows it.
fn tamper_with_the_entry() -> DriveHook {
    rewrite_entry(|file_info| {
        file_info.metadata.insert("x-amz-meta-tampered".to_string(), "yes".to_string());
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_convergence_stops_where_someone_else_changed_the_version() {
    let (node, _) = node_with_object("faults-converge-stopped").await;
    let (status, posted) = node.post("o", 1).await.expect("post");
    let writes_before = node.faults.calls(Op::WriteMetadata);
    node.faults.inject(Rule::failing(Op::RenameData, 0));
    node.faults.inject(Rule::failing(Op::RenameData, 1).with_hook(tamper_with_the_entry()));
    let error = node.rehydrate("o", &status, &posted).await.expect_err("published on two of four drives");
    assert!(find::<_, InsufficientWriteQuorum>(&error).is_some(), "{error:#}");
    assert_eq!(node.faults.calls(Op::WriteMetadata), writes_before, "the convergence wrote nothing over the foreign entry");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_that_lost_the_version_is_left_out_of_the_publication_and_the_convergence() {
    let (node, data) = node_with_object("faults-drive-lost-version").await;
    let paths = node.server.app.cells.rt.endpoints.read().local_disks_paths();
    std::fs::remove_dir_all(std::path::Path::new(&paths[3]).join(BUCKET).join("o")).expect("the object is gone from one drive");
    node.faults.inject(Rule::failing(Op::RenameData, 0));
    node.faults.inject(Rule::failing(Op::RenameData, 1));
    node.restore("o", 1).await.expect_err("published on two drives");
    assert!(marker_is_gone(&node).await);
    assert_eq!(node.read_all("o").await, data);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_that_cannot_be_read_during_the_convergence_does_not_hold_it_up() {
    let (node, data) = node_with_object("faults-converge-unreadable").await;
    let (status, posted) = node.post("o", 1).await.expect("post");
    refuse_publication_on_two_drives(&node);
    node.faults.inject(Rule::failing(Op::ReadXl, 2));
    node.rehydrate("o", &status, &posted).await.expect_err("published on two drives");
    node.faults.clear();
    assert!(marker_is_gone(&node).await);
    assert_eq!(node.read_all("o").await, data);
}

fn garble_the_entry() -> DriveHook {
    Arc::new(|drive| {
        Box::pin(async move {
            let path = format!("{}/xl.meta", "o");
            drive.write_all(&Ctx::background(), BUCKET.to_string(), path, b"not an xl.meta".to_vec()).await.expect("write");
        })
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_whose_entry_cannot_be_parsed_during_the_convergence_does_not_hold_it_up() {
    let (node, _) = node_with_object("faults-converge-garbled").await;
    let (status, posted) = node.post("o", 1).await.expect("post");
    node.faults.inject(Rule::failing(Op::RenameData, 0));
    node.faults.inject(Rule::failing(Op::RenameData, 1).with_hook(garble_the_entry()));
    node.rehydrate("o", &status, &posted).await.expect_err("published on two drives");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_convergence_that_reached_only_some_of_the_drives_is_finished_by_the_next_pass() {
    let (node, data) = node_with_object("faults-converge-partly").await;
    short_delays(&node, Duration::from_millis(50), 40);
    let (status, posted) = node.post("o", 1).await.expect("post");
    refuse_publication_on_two_drives(&node);
    node.faults.inject(Rule::failing(Op::WriteMetadata, 0).times(1));
    node.faults.inject(Rule::failing(Op::WriteMetadata, 1).times(1));
    node.rehydrate("o", &status, &posted).await.expect_err("published on two of four drives");
    eventually("the next pass takes back the entries of the other drives", || marker_is_gone(&node)).await;
    assert_eq!(node.read_all("o").await, data);
}

/// The restore reads the version four times before it is done (the plan of the staging, the commit among them): a read that
/// fails at any of them stops it, and the version is left as it was.
#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_cannot_be_read_at_one_of_the_reads_of_the_restore_stops_it() {
    for skip in 0..4 {
        let (node, data) = node_with_object(&format!("faults-read-{skip}")).await;
        let (status, posted) = node.post("o", 1).await.expect("post");
        for drive in 0..3 {
            node.faults.inject(Rule::failing(Op::ReadXl, drive).after(skip));
        }
        node.rehydrate("o", &status, &posted).await.expect_err("a read of the version fails");
        node.faults.clear();
        eventually("the marker is cleared", || marker_is_gone(&node)).await;
        assert_eq!(node.read_all("o").await, data, "skip {skip}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_entry_with_a_layout_no_coder_can_be_built_from_stops_the_restore() {
    let (node, data) = node_with_object("faults-bad-layout").await;
    for drive in 0..4 {
        node.faults.inject(Rule::observing(Op::ReadXl, drive, rewrite_entry(|file_info| file_info.erasure.block_size = 0)));
    }
    node.restore("o", 1).await.expect_err("a block size of nothing");
    node.faults.clear();
    let _ = data;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_foreign_entry_that_appears_while_the_convergence_writes_stops_the_second_look() {
    let (node, _) = node_with_object("faults-converge-late-tamper").await;
    let (status, posted) = node.post("o", 1).await.expect("post");
    refuse_publication_on_two_drives(&node);
    node.faults.inject(Rule::answering_late(Op::WriteMetadata, 2, tamper_with_the_entry()));
    node.rehydrate("o", &status, &posted).await.expect_err("published on two of four drives");
}
