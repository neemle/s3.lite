//! The queue of partial writes: the list a drive keeps at shutdown, the operations that need no healing, and a queue that is
//! closing, closed or full; the list that a restart finds on the drives.
use crate::{
    AppState, HEAL_MRF_META_FORMAT, HEAL_MRF_META_VERSION_V1, MRF_OPS_QUEUE_SIZE, PartialOperation, is_temporary_operation, new_mrf_state,
    parse_mrf_list,
};
use s3lite_ports::cmd::LocalDrives;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_testkit::services_server::TestServer;
use s3lite_time::Timestamp;
use std::sync::atomic::Ordering;
use std::time::Duration;

fn operation(object: &str) -> PartialOperation {
    PartialOperation { bucket: "bucket".to_string(), object: object.to_string(), ..Default::default() }
}

fn header(format: u16, version: u16) -> Vec<u8> {
    let mut list = format.to_le_bytes().to_vec();
    list.extend_from_slice(&version.to_le_bytes());
    list
}

fn list_of(operations: &[PartialOperation]) -> Vec<u8> {
    let mut list = header(HEAL_MRF_META_FORMAT, HEAL_MRF_META_VERSION_V1);
    for operation in operations {
        list = operation.marshal_msg(list).unwrap();
    }
    list
}

fn objects(operations: &[PartialOperation]) -> Vec<&str> {
    operations.iter().map(|operation| operation.object.as_str()).collect()
}

#[test]
fn a_list_without_a_complete_header_is_refused() {
    for list in [&[][..], &[1], &[1, 0], &[1, 0, 1]] {
        let error = parse_mrf_list(list).expect_err("a header is four bytes");
        assert_eq!(error.to_string(), "heal mrf: no data", "{list:?}");
    }
}

#[test]
fn a_list_of_an_unknown_format_or_version_is_refused() {
    assert_eq!(parse_mrf_list(&header(2, 1)).expect_err("format").to_string(), "heal mrf: unknown format: 2");
    assert_eq!(parse_mrf_list(&header(1, 7)).expect_err("version").to_string(), "heal mrf: unknown version: 7");
    // the format is read first
    assert_eq!(parse_mrf_list(&header(0, 0)).expect_err("both").to_string(), "heal mrf: unknown format: 0");
}

#[test]
fn a_list_holds_its_operations_in_the_order_they_were_queued() {
    assert!(parse_mrf_list(&list_of(&[])).unwrap().is_empty(), "the header alone is an empty list");
    let queued = [operation("a"), PartialOperation { versions: vec![3u8; 32], bitrot_scan: true, set_index: 2, pool_index: 1, ..operation("b") }, operation("")];
    let parsed = parse_mrf_list(&list_of(&queued)).unwrap();
    assert_eq!(objects(&parsed), ["a", "b", ""]);
    assert_eq!((parsed[1].versions.clone(), parsed[1].bitrot_scan, parsed[1].set_index, parsed[1].pool_index), (vec![3u8; 32], true, 2, 1));
    assert!(parsed.iter().all(|operation| operation.bucket == "bucket"));
}

#[test]
fn an_operation_that_cannot_be_read_ends_the_list_and_keeps_the_ones_before_it() {
    let mut list = list_of(&[operation("first"), operation("second")]);
    list.extend_from_slice(&[0xc1, 0xc1, 0xc1]);
    assert_eq!(objects(&parse_mrf_list(&list).unwrap()), ["first", "second"]);
    // an operation cut in the middle
    let whole = list_of(&[operation("first"), operation("second")]);
    let cut = &whole[..whole.len() - 3];
    assert_eq!(objects(&parse_mrf_list(cut).unwrap()), ["first"]);
}

#[test]
fn only_the_temporary_objects_of_the_system_volume_need_no_healing() {
    let meta = ".test.sys";
    let temporary = |bucket: &str, object: &str| is_temporary_operation(&PartialOperation { bucket: bucket.to_string(), object: object.to_string(), ..Default::default() }, meta);
    for object in ["tmp/upload", "multipart/abc/part.1", "tmp-old/x", "buckets/photos/.metacache/listing"] {
        assert!(temporary(meta, object), "{object}");
    }
    assert!(!temporary(meta, "buckets/photos/.usage-cache.bin"), "the other files of the system volume are healed");
    assert!(!temporary(meta, "config/config.json"));
    assert!(!temporary("photos", "tmp/upload"), "a bucket of a user is healed whatever its object is called");
    assert!(!temporary("", ""));
}

#[test]
fn an_operation_is_queued_until_the_queue_closes_for_new_ones() {
    let state = new_mrf_state();
    state.add_partial_op(operation("kept"));
    assert_eq!(state.wg.load(Ordering::SeqCst), 0, "the call is done");

    state.closing.store(1, Ordering::SeqCst);
    state.add_partial_op(operation("while closing"));
    assert_eq!(state.wg.load(Ordering::SeqCst), 0, "a call that is dropped is done too");

    state.closed.store(1, Ordering::SeqCst);
    state.add_partial_op(operation("after closing"));

    let mut receiver = state.op_ch_rx.try_lock().expect("nobody else holds the queue");
    assert_eq!(receiver.try_recv().unwrap().object, "kept");
    assert!(receiver.try_recv().is_err(), "nothing was queued after the first one");
}

#[test]
fn a_full_queue_drops_the_operation_it_cannot_take() {
    let state = new_mrf_state();
    for index in 0..MRF_OPS_QUEUE_SIZE {
        state.add_partial_op(PartialOperation { queued: Timestamp::default(), version_id: index.to_string(), ..Default::default() });
    }
    state.add_partial_op(operation("overflow"));
    let mut receiver = state.op_ch_rx.try_lock().unwrap();
    let mut queued = 0;
    let mut last = None;
    while let Ok(next) = receiver.try_recv() {
        queued += 1;
        last = Some(next);
    }
    assert_eq!(queued, MRF_OPS_QUEUE_SIZE);
    assert_eq!(last.unwrap().version_id, (MRF_OPS_QUEUE_SIZE - 1).to_string(), "the overflow is the one that is lost");
}

#[tokio::test]
async fn the_serialised_queue_is_a_list_that_reads_back_and_empties_the_queue() {
    let state = new_mrf_state();
    for object in ["x", "y", "z"] {
        state.add_partial_op(operation(object));
    }
    let serialised = state.serialise_queue().await.into_inner();
    assert_eq!(objects(&parse_mrf_list(&serialised).unwrap()), ["x", "y", "z"]);
    assert!(state.op_ch_rx.lock().await.try_recv().is_err());
    // an empty queue is the header alone
    assert_eq!(state.serialise_queue().await.into_inner(), header(HEAL_MRF_META_FORMAT, HEAL_MRF_META_VERSION_V1));
}

#[tokio::test]
async fn a_shutdown_without_drives_closes_the_queue_after_the_calls_that_are_adding() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let state = std::sync::Arc::new(new_mrf_state());
    state.add_partial_op(operation("queued"));
    // a caller that is in the middle of adding an operation
    state.wg.fetch_add(1, Ordering::SeqCst);
    let shutting_down = tokio::spawn({
        let state = state.clone();
        async move { state.shutdown(&LocalDrives::default(), &app.cells.rt.sys_dirs()).await }
    });
    while state.closing.load(Ordering::SeqCst) == 0 {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(!shutting_down.is_finished(), "the shutdown waits for the call");
    assert_eq!(state.closed.load(Ordering::SeqCst), 0);

    state.wg.fetch_sub(1, Ordering::SeqCst);
    shutting_down.await.unwrap();
    assert_eq!((state.closing.load(Ordering::SeqCst), state.closed.load(Ordering::SeqCst)), (1, 1));
    assert!(state.quit.is_cancelled());
    state.add_partial_op(operation("late"));
    // no drive took the list: what was queued is still there, and the operation that came late is not
    let mut receiver = state.op_ch_rx.lock().await;
    assert_eq!(receiver.try_recv().unwrap().object, "queued");
    assert!(receiver.try_recv().is_err(), "the closed queue takes nothing");
}

#[tokio::test]
async fn a_shutdown_with_nothing_queued_saves_nothing_and_says_nothing() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let state = new_mrf_state();
    state.shutdown(&LocalDrives::default(), &app.cells.rt.sys_dirs()).await;
    assert_eq!((state.closing.load(Ordering::SeqCst), state.closed.load(Ordering::SeqCst)), (1, 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_queue_is_kept_on_the_first_drive_that_takes_it_and_found_again_after_a_restart() {
    let (server, faults) = TestServer::start_faulty("mrf-persist").await;
    let app = server.app;
    let sys_dirs = app.cells.rt.sys_dirs();
    let before = new_mrf_state();
    for object in ["one", "two"] {
        before.add_partial_op(operation(object));
    }
    // the first drive refuses the list: the next one keeps it
    faults.inject(Rule::failing(Op::CreateFile, 0).times(4));
    before.shutdown(&app.infra.drives, &sys_dirs).await;
    faults.clear();

    let after = new_mrf_state();
    after.start_mrf_persistence(&app.infra.drives, &sys_dirs).await;
    let mut receiver = after.op_ch_rx.lock().await;
    assert_eq!(receiver.try_recv().unwrap().object, "one");
    assert_eq!(receiver.try_recv().unwrap().object, "two");
    assert!(receiver.try_recv().is_err());
    drop(receiver);

    // the list is deleted once it was read: a second restart finds nothing
    let again = new_mrf_state();
    again.start_mrf_persistence(&app.infra.drives, &sys_dirs).await;
    assert!(again.op_ch_rx.lock().await.try_recv().is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_list_a_drive_keeps_that_cannot_be_read_back_is_skipped() {
    let (server, _) = TestServer::start_faulty("mrf-damaged").await;
    let app = server.app;
    let sys_dirs = app.cells.rt.sys_dirs();
    // a damaged list on every drive: no operation comes back, and the start does not stop
    let damaged = new_mrf_state();
    damaged.add_partial_op(operation("lost"));
    let mut list = damaged.serialise_queue().await.into_inner();
    list[0] = 9;
    for drive in app.infra.drives.snapshot().into_iter().flatten() {
        let mut reader = std::io::Cursor::new(list.clone());
        drive.create_file(&s3lite_ctx::Ctx::background(), String::new(), crate::mrf_list_path(&sys_dirs), s3lite_ports::ports::storage::FileSource { size: -1, reader: &mut reader }).await.unwrap();
    }
    let restarted = new_mrf_state();
    restarted.start_mrf_persistence(&app.infra.drives, &sys_dirs).await;
    assert!(restarted.op_ch_rx.lock().await.try_recv().is_err());
}

#[tokio::test]
async fn reading_the_partial_operation_queue_preserves_fifo_and_wakes_on_cancellation() {
    let state = new_mrf_state();
    state.add_partial_op(operation("first"));
    state.add_partial_op(operation("second"));
    assert_eq!(state.next_operation().await.unwrap().object, "first");
    assert_eq!(state.next_operation().await.unwrap().object, "second");

    let mut next = Box::pin(state.next_operation());
    assert!(futures::poll!(&mut next).is_pending());
    state.quit.cancel();
    assert!(next.await.is_none());
}

#[tokio::test]
async fn the_mrf_worker_drains_temporary_system_operations_before_a_closed_queue_ends() {
    let state = new_mrf_state();
    const META: &str = ".test.sys";
    for name in ["tmp/upload", "multipart/parts/part.1", "buckets/photos/.metacache/listing"] {
        state.add_partial_op(PartialOperation {
            bucket: META.to_string(),
            ..operation(name)
        });
    }
    state.op_ch_rx.lock().await.close();
    let background = crate::new_heal_state(s3lite_ctx::Ctx::background(), false);

    state.heal_routine(background, META).await;

    let mut receiver = state.op_ch_rx.lock().await;
    assert!(matches!(receiver.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Disconnected)));
}

#[test]
fn the_partial_operation_hook_receives_operations_in_place_of_the_installed_queue() {
    use crate::MrfQueue;
    use std::sync::Arc;

    let app = AppState::new();
    let queue = Arc::new(new_mrf_state());
    app.heal.mrf_state.svc_set(Some(queue.clone()));
    let recorded = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let capture = recorded.clone();
    let hook: Box<dyn Fn(PartialOperation) + Send + Sync> = Box::new(move |op| {
        capture.lock().push(op);
    });
    app.heal.mrf_partial_op_hook.store(Some(Arc::new(hook)));

    MrfQueue::add_partial_op(&app.heal, operation("captured"));
    let mut receiver = queue.op_ch_rx.try_lock().unwrap();
    assert_eq!(objects(&recorded.lock()), ["captured"]);
    assert!(matches!(receiver.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Empty)));

    app.heal.mrf_partial_op_hook.store(None);
    MrfQueue::add_partial_op(&app.heal, operation("queued"));
    assert_eq!(receiver.try_recv().unwrap().object, "queued");
    assert_eq!(objects(&recorded.lock()), ["captured"]);
}

#[tokio::test]
async fn a_rejected_mrf_write_reuses_the_serialized_queue_on_the_next_drive() {
    use crate::mrf_drive_tests::MrfDrive;
    use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
    use s3lite_ports::ports::storage::StorageAPI;
    use std::sync::{Arc, Mutex};
    use std::sync::atomic::AtomicBool;

    let dirs = SysDirs::standard();
    let deny_first_write = Arc::new(AtomicBool::new(true));
    let drives: [Arc<MrfDrive>; 2] = std::array::from_fn(|_| Arc::new(MrfDrive {
        saved: Mutex::new(None),
        fail_next_write: deny_first_write.clone(),
        path: crate::mrf_list_path(&dirs),
    }));
    let registry = LocalDrives::new();
    registry.replace_map(drives.iter().enumerate().map(|(index, drive)| {
        (index.to_string(), drive.clone() as Arc<dyn StorageAPI>)
    }).collect());
    let queue = new_mrf_state();
    queue.add_partial_op(operation("first"));
    queue.add_partial_op(operation("second"));

    queue.shutdown(&registry, &dirs).await;
    assert!(!deny_first_write.load(Ordering::SeqCst));
    assert_eq!(drives.iter().filter(|drive| drive.saved.lock().unwrap().is_some()).count(), 1);

    let restarted = new_mrf_state();
    restarted.start_mrf_persistence(&registry, &dirs).await;
    let mut pending = restarted.op_ch_rx.lock().await;
    assert_eq!(pending.try_recv().unwrap().object, "first");
    assert_eq!(pending.try_recv().unwrap().object, "second");
    assert!(pending.try_recv().is_err());
    assert!(drives.iter().all(|drive| drive.saved.lock().unwrap().is_none()));
}

#[tokio::test]
async fn an_unreadable_mrf_list_is_preserved_for_inspection() {
    use crate::mrf_drive_tests::MrfDrive;
    use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
    use s3lite_ports::ports::storage::StorageAPI;
    use std::sync::{Arc, Mutex};

    let dirs = SysDirs::standard();
    let bad_header = header(99, HEAL_MRF_META_VERSION_V1);
    let drive = Arc::new(MrfDrive {
        saved: Mutex::new(Some(bad_header.clone())),
        fail_next_write: Default::default(),
        path: crate::mrf_list_path(&dirs),
    });
    let registry = LocalDrives::new();
    registry.replace_map(std::collections::HashMap::from([
        ("invalid".into(), drive.clone() as Arc<dyn StorageAPI>),
    ]));
    let restarted = new_mrf_state();

    restarted.start_mrf_persistence(&registry, &dirs).await;

    assert!(restarted.op_ch_rx.lock().await.try_recv().is_err());
    assert_eq!(*drive.saved.lock().unwrap(), Some(bad_header));
}
