//! Restores that meet an unreachable peer, a pool change, a slow lock, a node that stops and entries that others rewrote.
use crate::fixture::{BUCKET, Node, eventually, has_restored_copy, payload, rewrite_entry};
use s3lite_ctx::Ctx;
use s3lite_errkit::{find, has};
use s3lite_ports::cmd::{ObjectLayer, ObjectOptions, ObjectRef};
use s3lite_testkit::drive_faults::{DriveFaults, DriveHook, Op, Rule};
use s3lite_types::cmd::{EndpointCtx, InsufficientWriteQuorum, RestoreError, create_server_endpoints};
use s3lite_types::reloc::layout::PoolDisksLayout;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

async fn node_with_object(tag: &str) -> (Node, Vec<u8>) {
    let node = Node::start(tag).await;
    let data = payload(200_000);
    node.transitioned("o", &data).await;
    (node, data)
}

fn drive_paths(node: &Node) -> Vec<String> {
    node.server.app.cells.rt.endpoints.read().local_disks_paths()
}

fn copy_tree(source: &std::path::Path, destination: &std::path::Path) {
    std::fs::create_dir_all(destination).expect("directory");
    for entry in std::fs::read_dir(source).expect("source") {
        let entry = entry.expect("entry");
        let target = destination.join(entry.file_name());
        if entry.file_type().expect("type").is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("copy");
        }
    }
}

fn shortened_lock_wait(node: &Node) {
    let short = Duration::from_millis(100);
    *node.server.app.ilm.restore_lock_timeout.write() = s3lite_services::domain::kernel::dynamic_timeouts::new_dynamic_timeout(short, short);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restore_is_refused_while_a_server_of_the_cluster_cannot_be_reached() {
    let (node, _) = node_with_object("reach-gate").await;
    let app = node.server.app;
    let local = drive_paths(&node);
    let remote: Vec<String> = (1..=4).map(|number| format!("http://10.255.255.1:9000/d{number}")).collect();
    let layouts = vec![
        PoolDisksLayout { cmdline: local.join(" "), layout: vec![local.clone()] },
        PoolDisksLayout { cmdline: "http://10.255.255.1:9000/d{1...4}".to_string(), layout: vec![remote] },
    ];
    let (pools, _) = create_server_endpoints("127.0.0.1:9000", &layouts, false, &EndpointCtx::default()).expect("endpoints");
    app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    *app.cells.rt.srv_port.write() = "9000".to_string();
    *app.notify.notification_sys.write() = Some(Arc::new(s3lite_services::cmd::new_notification_sys(pools, app)));
    let (status, posted) = node.post("o", 1).await.expect("a POST does not ask the gate");
    let error = node.rehydrate("o", &status, &posted).await.expect_err("the peer cannot be reached");
    assert!(error.to_string().contains("not reachable"), "{error:#}");
    eventually("the marker is cleared", || async { node.try_info("o").await.is_some_and(|info| !info.restore_ongoing) }).await;
}

/// Moves the directory of the object "o" on each of the four drives of the pool `from` to the same drive of the pool `to`.
async fn move_the_object_between_pools(paths: Vec<String>, from: usize, to: usize) {
    for drive in 0..4 {
        let source = std::path::Path::new(&paths[from * 4 + drive]).join(BUCKET).join("o");
        copy_tree(&source, &std::path::Path::new(&paths[to * 4 + drive]).join(BUCKET).join("o"));
        std::fs::remove_dir_all(&source).expect("moved away");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_moved_to_another_pool_meanwhile_is_not_published() {
    let node = Node::start_pools("reach-moved", 2).await;
    node.transitioned("o", &payload(200_000)).await;
    let paths = drive_paths(&node);
    let from = if std::path::Path::new(&paths[0]).join(BUCKET).join("o").exists() { 0 } else { 1 };
    let to = 1 - from;
    *node.tier.on_get.lock() = Some(Arc::new(move || Box::pin(move_the_object_between_pools(paths.clone(), from, to))));
    let error = node.restore("o", 1).await.expect_err("the version lives in the other pool now");
    assert!(has(&error, &RestoreError::RestoreMoved), "{error:#}");
}

/// Makes the reads of the entries fail on the first three drives.
async fn fail_the_reads_on_three_drives(faults: Arc<DriveFaults>) {
    for drive in 0..3 {
        faults.inject(Rule::failing(Op::ReadXl, drive));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_cannot_be_read_when_the_copy_is_published_fails_the_restore_with_the_reason() {
    let (node, _) = node_with_object("reach-unreadable-at-commit").await;
    *node.server.app.ilm.restore_recovery_delays.write() = vec![Duration::from_millis(50); 2];
    let faults = node.faults.clone();
    *node.tier.on_get.lock() = Some(Arc::new(move || Box::pin(fail_the_reads_on_three_drives(faults.clone()))));
    let error = node.restore("o", 1).await.expect_err("the drives cannot be read");
    assert!(!has(&error, &RestoreError::RestoreMoved), "{error:#}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    node.faults.clear();
    assert!(node.info("o").await.restore_ongoing, "the retries could not clear the marker either");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_direct_restore_keeps_waiting_for_the_restore_lock_of_a_running_restore() {
    let (node, data) = node_with_object("reach-waits-for-lock").await;
    shortened_lock_wait(&node);
    let held = node.hold(BUCKET, "restore/restore-bucket/o/null", true).await;
    let node = Arc::new(node);
    let waiting = node.clone();
    let restoring = tokio::spawn(async move { waiting.restore_directly("o", "", 1).await });
    tokio::time::sleep(Duration::from_millis(450)).await;
    assert!(!restoring.is_finished(), "the restore waits for the lock");
    held.release();
    restoring.await.expect("task").expect("the lock came free");
    assert_eq!(node.read_all("o").await, data);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_caller_that_gives_up_while_it_waits_for_the_restore_lock_gets_an_error() {
    let (node, _) = node_with_object("reach-gives-up").await;
    shortened_lock_wait(&node);
    let held = node.hold(BUCKET, "restore/restore-bucket/o/null", true).await;
    let caller = Ctx::background().child();
    let cancel = caller.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(350)).await;
        cancel.cancel();
    });
    node.restore_directly_in(&caller, "o", "", 1).await.expect_err("the caller gave up");
    held.release();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_post_of_a_caller_that_has_given_up_is_refused_without_a_timeout() {
    let (node, _) = node_with_object("reach-post-cancelled").await;
    let target = node.info("o").await;
    let caller = Ctx::background().child();
    caller.cancel();
    let mut options = ObjectOptions::default();
    options.transition.restore_request = Some(Arc::new(Default::default()));
    let error = node.objects().restore_request(&caller, ObjectRef::new(BUCKET, "o"), options, target).await.err().expect("cancelled");
    assert!(find::<_, s3lite_types::cmd::OperationTimedOut>(&error).is_none(), "{error:#}");
}

fn sleep_before_the_read(delay: Duration) -> DriveHook {
    Arc::new(move |_| Box::pin(async move { tokio::time::sleep(delay).await }))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_post_that_cannot_tell_in_time_whether_a_restore_runs_says_so() {
    let (node, _) = node_with_object("reach-slow-drives").await;
    let target = node.info("o").await;
    let held = node.hold(BUCKET, "restore/restore-bucket/o/null", true).await;
    for drive in 0..4 {
        node.faults.inject(Rule::answering_late(Op::ReadXl, drive, sleep_before_the_read(Duration::from_millis(2500))));
    }
    let mut options = ObjectOptions::default();
    options.transition.restore_request = Some(Arc::new(Default::default()));
    let error = node.objects().restore_request(&Ctx::background(), ObjectRef::new(BUCKET, "o"), options, target).await.err().expect("too slow");
    assert!(error.to_string().to_lowercase().contains("insufficient"), "the deadline shows as a quorum error: {error:#}");
    assert!(!has(&error, &RestoreError::RestoreInProgress));
    held.release();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_that_stops_ends_the_retries_of_a_failed_restore() {
    let (node, _) = node_with_object("reach-shutdown").await;
    *node.server.app.ilm.restore_recovery_delays.write() = vec![Duration::from_millis(300)];
    let (status, posted) = node.post("o", 1).await.expect("post");
    node.tier.fail_get.store(true, Ordering::SeqCst);
    for drive in 0..4 {
        node.faults.inject(Rule::failing(Op::WriteMetadata, drive));
    }
    let writes = node.faults.calls(Op::WriteMetadata);
    node.rehydrate("o", &status, &posted).await.expect_err("the tier is down");
    eventually("the first cleanup wrote and failed", || async { node.faults.calls(Op::WriteMetadata) >= writes + 8 }).await;
    node.server.app.ilm.restore_shutdown.cancel();
    node.faults.clear();
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert!(node.info("o").await.restore_ongoing, "the retry that would have cleared the marker never ran");
}

fn refuse_two(node: &Node) {
    node.faults.inject(Rule::failing(Op::RenameData, 0));
    node.faults.inject(Rule::failing(Op::RenameData, 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_that_stops_ends_the_retries_of_a_convergence() {
    let (node, _) = node_with_object("reach-shutdown-converge").await;
    *node.server.app.ilm.restore_publication_delays.write() = vec![Duration::from_millis(300)];
    let (status, posted) = node.post("o", 1).await.expect("post");
    refuse_two(&node);
    for drive in 0..4 {
        node.faults.inject(Rule::failing(Op::WriteMetadata, drive).times(1));
    }
    node.rehydrate("o", &status, &posted).await.expect_err("published on two drives");
    node.server.app.ilm.restore_shutdown.cancel();
    let writes = node.faults.calls(Op::WriteMetadata);
    node.faults.clear();
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(node.faults.calls(Op::WriteMetadata), writes, "the retry never ran");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_retry_of_the_convergence_stops_where_someone_else_changed_the_version() {
    let (node, _) = node_with_object("reach-retry-stopped").await;
    *node.server.app.ilm.restore_publication_delays.write() = vec![Duration::from_millis(400); 3];
    let (status, posted) = node.post("o", 1).await.expect("post");
    refuse_two(&node);
    for drive in 0..4 {
        node.faults.inject(Rule::failing(Op::WriteMetadata, drive).times(1));
    }
    node.rehydrate("o", &status, &posted).await.expect_err("published on two drives");
    let tamper = rewrite_entry(|file_info| {
        file_info.metadata.insert("x-amz-meta-tampered".to_string(), "yes".to_string());
    });
    node.faults.inject(Rule::observing(Op::ReadXl, 2, tamper));
    let writes = node.faults.calls(Op::WriteMetadata);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(node.faults.calls(Op::WriteMetadata), writes, "the retry stopped at the entry it does not know");
}

#[tokio::test(flavor = "multi_thread")]
async fn drives_that_name_other_replaced_data_directories_keep_them() {
    for (name, rewritten) in [("another", "6c1a2f64-8f6e-4bd2-9b1e-0c7a8d9e1f99"), ("none", "")] {
        let (node, data) = node_with_object(&format!("reach-replaced-{name}")).await;
        node.restore("o", 1).await.expect("first restore");
        let data_dir = rewritten.to_string();
        let change = rewrite_entry(move |file_info| file_info.data_dir = data_dir.clone());
        node.faults.inject(Rule::observing(Op::RenameData, 1, change));
        node.restore_directly("o", "", 2).await.expect("second restore");
        assert_eq!(node.read_all("o").await, data, "{name}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_publication_that_has_too_few_drives_to_go_to_fails_before_it_writes() {
    let (node, _) = node_with_object("reach-few-targets").await;
    node.faults.inject(Rule::failing(Op::CreateFile, 0));
    let paths = drive_paths(&node);
    let lose_the_object = Rule::observing(
        Op::CheckParts,
        2,
        Arc::new(move |_| {
            let victim = std::path::Path::new(&paths[1]).join(BUCKET).join("o");
            Box::pin(async move { std::fs::remove_dir_all(victim).expect("the object is gone from a drive") })
        }),
    );
    node.faults.inject(lose_the_object);
    let error = node.restore("o", 1).await.expect_err("two drives hold the staged copy and the version");
    assert!(find::<_, InsufficientWriteQuorum>(&error).is_some(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_with_an_unreadable_entry_is_left_out_of_the_status_update() {
    let (node, data) = node_with_object("reach-garbled-entry").await;
    let paths = drive_paths(&node);
    std::fs::write(std::path::Path::new(&paths[3]).join(BUCKET).join("o").join("xl.meta"), b"not an xl.meta").expect("garbled");
    node.restore("o", 1).await.expect("restore on the other drives");
    assert_eq!(node.read_all("o").await, data);
    assert!(has_restored_copy(&node.info("o").await));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_entry_that_keeps_inline_data_keeps_it_in_the_status_update() {
    let (node, _) = node_with_object("reach-inline").await;
    let inline_key = format!("{}inline-data", s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER);
    for drive in 0..4 {
        let key = inline_key.clone();
        let mark_inline = rewrite_entry(move |file_info| {
            file_info.metadata.insert(key.clone(), "true".to_string());
        });
        node.faults.inject(Rule::observing(Op::ReadXl, drive, mark_inline));
    }
    let (status, _) = node.post("o", 1).await.expect("post");
    assert!(status.attempt.is_some());
}

/// Takes the object lock of "o" and never lets it go; `release` runs 300 ms later.
async fn hold_the_object_lock_and_release_later(objects: Arc<dyn ObjectLayer>, release: impl FnOnce() + Send + 'static) {
    let lock = objects.new_object_ns_lock(BUCKET, "o");
    let wait = s3lite_services::domain::kernel::dynamic_timeouts::new_dynamic_timeout(Duration::from_secs(30), Duration::from_secs(30));
    let context = lock.get_lock(&Ctx::background(), &wait).await.expect("lock");
    std::mem::forget((lock, context));
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        release();
    });
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restore_that_loses_its_lock_while_it_waits_for_the_object_lock_is_abandoned() {
    let (node, _) = node_with_object("reach-object-lock").await;
    let (status, posted) = node.post("o", 1).await.expect("post");
    let owner = status.owner.clone().expect("owner");
    let objects = node.objects();
    *node.tier.on_get.lock() = Some(Arc::new(move || {
        let owner = owner.clone();
        Box::pin(hold_the_object_lock_and_release_later(objects.clone(), move || owner.release()))
    }));
    node.rehydrate("o", &status, &posted).await.expect_err("the restore lock was lost while the object lock was awaited");
}
