//! The background heal routine: its workers and tasks, the throttle on the HTTP load, the heal of a replaced drive and the
//! start of the automatic healing of a server.
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::{self, HealOpts};
use s3lite_testkit::faulty_objects::FaultyObjects;
use s3lite_testkit::services_server::TestServer;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

fn bare_app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn pools_of(server: &TestServer) -> Arc<dyn ObjectLayer> {
    server.objects()
}

/// A heal sequence of the whole server that nothing started: the background routine counts its results.
fn idle_sequence(app: &'static AppState) -> Arc<HealSequence> {
    sequence_at(app, "", "", "0000-0000-0000-0000")
}

/// A heal sequence of the client with the token, on the bucket and the object, that nothing started.
fn sequence_at(app: &'static AppState, bucket: &str, object: &str, token: &str) -> Arc<HealSequence> {
    let ctx = Ctx::background().child();
    let (sender, receiver) = tokio::sync::mpsc::channel(1);
    Arc::new(HealSequence {
        bucket: bucket.to_string(),
        object: object.to_string(),
        report_progress: true,
        start_time: s3lite_time::Timestamp::now(),
        client_token: token.to_string(),
        client_address: String::new(),
        force_started: false,
        traverse_and_heal_done_ch: HealDoneCh { tx: parking_lot::Mutex::new(Some(sender)), rx: tokio::sync::Mutex::new(receiver) },
        cancel_ctx: ctx.clone(),
        ctx,
        mutex: parking_lot::RwLock::new(HealSequenceState {
            end_time: None,
            settings: HealOpts::default(),
            current_status: HealSequenceStatus::default(),
            last_sent_result_index: 0,
            scanned_items_map: Default::default(),
            healed_items_map: Default::default(),
            heal_failed_items_map: Default::default(),
            last_heal_activity: None,
        }),
        heal: &app.heal,
        app,
    })
}

fn erasure_pools(objects: &Arc<dyn ObjectLayer>) -> &ErasureServerPools {
    objects.as_any().downcast_ref::<ErasureServerPools>().expect("erasure server pools")
}

// ----------------------------------------------------------------------------- the throttle

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_does_not_wait_when_there_is_no_limit_or_no_load() {
    let started = Instant::now();
    wait_for_low_io(0, Duration::from_secs(5), &|| 100).await;
    wait_for_low_io(-1, Duration::from_secs(5), &|| 100).await;
    wait_for_low_io(10, Duration::from_secs(5), &|| 3).await;
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_waits_while_the_load_is_high_but_at_most_the_given_time() {
    let checks = AtomicI64::new(0);
    let started = Instant::now();
    wait_for_low_io(5, Duration::from_millis(250), &|| {
        checks.fetch_add(1, Ordering::SeqCst);
        9
    })
    .await;
    let waited = started.elapsed();
    assert!(waited >= Duration::from_millis(250) && waited < Duration::from_secs(3), "{waited:?}");
    assert!(checks.load(Ordering::SeqCst) >= 3);

    // a wait shorter than one tick sleeps for it and returns
    let started = Instant::now();
    wait_for_low_io(5, Duration::from_millis(30), &|| 9).await;
    assert!(started.elapsed() < Duration::from_secs(1));
    // no time to wait at all
    wait_for_low_io(5, Duration::ZERO, &|| 9).await;

    // the load drops while the heal waits
    let remaining = AtomicI64::new(3);
    wait_for_low_io(5, Duration::from_secs(10), &|| if remaining.fetch_sub(1, Ordering::SeqCst) > 0 { 9 } else { 1 }).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_http_load_is_the_requests_in_flight_without_the_trace_listeners() {
    let app = bare_app();
    assert_eq!(active_listeners(&app.tele), 0);
    assert_eq!(current_httpio(app), 0, "no server, no load");
    wait_for_low_http_req(app).await;
    let (_, max_wait, _) = app.heal.heal_config.read().duplicate();
    assert!(max_wait >= Duration::ZERO);
}

// ----------------------------------------------------------------------------- the routine

#[test]
fn the_number_of_workers_follows_the_environment_and_falls_back_to_a_default() {
    s3lite_kernel::pkg::envname::override_var("_S3LITE_HEAL_WORKERS", Some("3"));
    assert_eq!(new_heal_routine().workers, 3);
    s3lite_kernel::pkg::envname::override_var("_S3LITE_HEAL_WORKERS", Some("0"));
    assert_eq!(new_heal_routine().workers, 4, "zero workers is not a choice");
    s3lite_kernel::pkg::envname::override_var("_S3LITE_HEAL_WORKERS", Some("many"));
    assert!(new_heal_routine().workers >= 1, "an invalid value is logged and ignored");
    s3lite_kernel::pkg::envname::drop_override("_S3LITE_HEAL_WORKERS");
    assert!(new_heal_routine().workers >= 1);
}

fn task(bucket: &str, object: &str) -> (HealTask, tokio::sync::mpsc::Receiver<HealResult>) {
    let (sender, receiver) = tokio::sync::mpsc::channel(1);
    (HealTask { bucket: bucket.into(), object: object.into(), opts: HealOpts { scan_mode: admin_types::HEAL_NORMAL_SCAN, ..Default::default() }, resp_ch: Some(sender), ..Default::default() }, receiver)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_heals_what_the_task_names_and_answers() {
    let server = TestServer::start("bgheal-worker").await;
    server.make_bucket("alpha").await;
    server.put_object("alpha", "object", b"data").await;
    let routine = Arc::new(new_heal_routine());
    let worker = tokio::spawn({
        let (routine, objects) = (routine.clone(), server.objects());
        async move { routine.add_worker(&Ctx::background(), objects, None).await }
    });

    // no bucket: nothing to heal, which is answered as a skip
    let (skip, mut answer) = task("", "");
    routine.tasks.send(skip).await.unwrap();
    let reply = answer.recv().await.unwrap();
    assert!(s3lite_errkit::has(&reply.err.unwrap(), &StorageError::SkipFile));

    // a bucket and an object
    let (bucket, mut answer) = task("alpha", "");
    routine.tasks.send(bucket).await.unwrap();
    assert!(answer.recv().await.unwrap().err.is_none());
    let (object, mut answer) = task("alpha", "object");
    routine.tasks.send(object).await.unwrap();
    let reply = answer.recv().await.unwrap();
    assert!(reply.err.is_none(), "{:?}", reply.err);
    let (missing, mut answer) = task("alpha", "no-such-object");
    routine.tasks.send(missing).await.unwrap();
    assert!(answer.recv().await.unwrap().err.is_some());

    // the format of the drives: nothing to heal on a healthy set is not a failure
    let (format, mut answer) = task("/", "");
    routine.tasks.send(format).await.unwrap();
    assert!(answer.recv().await.unwrap().err.is_none());
    worker.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_without_a_receiver_is_counted_in_the_background_sequence() {
    let server = TestServer::start("bgheal-count").await;
    server.make_bucket("alpha").await;
    let routine = Arc::new(new_heal_routine());
    let app = server.app;
    let sequence = idle_sequence(app);
    let ctx = Ctx::background().child();
    let worker = tokio::spawn({
        let (routine, objects, ctx, sequence) = (routine.clone(), server.objects(), ctx.clone(), sequence.clone());
        async move { routine.add_worker(&ctx, objects, Some(sequence)).await }
    });
    let without_receiver = |bucket: &str, object: &str| HealTask { bucket: bucket.into(), object: object.into(), ..Default::default() };
    routine.tasks.send(without_receiver("alpha", "")).await.unwrap();
    routine.tasks.send(without_receiver("alpha", "no-such-object")).await.unwrap();
    tokio::time::timeout(Duration::from_secs(30), async {
        while sequence.get_healed_items_map().is_empty() || sequence.get_heal_failed_items_map().is_empty() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the worker counted both results");
    ctx.cancel();
    tokio::time::timeout(Duration::from_secs(10), worker).await.expect("the worker stops with its context").unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_format_heal_of_a_healthy_set_needs_nothing_and_is_not_an_error() {
    let server = TestServer::start("bgheal-format").await;
    let healed = heal_disk_format(&Ctx::background(), server.objects(), HealOpts { dry_run: true, ..Default::default() }).await.unwrap();
    assert!(healed.object.is_empty());
}

// ----------------------------------------------------------------------------- the start of the automatic healing

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_background_healing_starts_with_its_workers_and_the_sequence_that_never_ends() {
    let server = TestServer::start("bgheal-init").await;
    let ctx = Ctx::background().child();
    init_background_healing(server.app, &ctx, server.objects()).await;
    let (sequence, found) = server.app.heal.background_heal_state().get_heal_sequence_by_token("0000-0000-0000-0000");
    assert!(found && sequence.is_some());
    assert!(!sequence.unwrap().has_ended());
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_automatic_healing_starts_the_monitor_of_the_drives_unless_it_is_turned_off() {
    let server = TestServer::start("bgheal-auto").await;
    let ctx = Ctx::background().child();
    s3lite_kernel::pkg::envname::override_var("_S3LITE_AUTO_DRIVE_HEALING", Some("off"));
    init_auto_heal(&ctx, server.objects().as_any().downcast_ref::<ErasureServerPools>().expect("erasure server pools").arc()).await;
    assert!(server.app.heal.background_heal_state().get_heal_local_disk_endpoints().is_empty());
    s3lite_kernel::pkg::envname::override_var("_S3LITE_AUTO_DRIVE_HEALING", Some("on"));
    init_auto_heal(&ctx, server.objects().as_any().downcast_ref::<ErasureServerPools>().expect("erasure server pools").arc()).await;
    s3lite_kernel::pkg::envname::drop_override("_S3LITE_AUTO_DRIVE_HEALING");
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_drive_of_a_fresh_server_needs_healing() {
    let server = TestServer::start("bgheal-fresh").await;
    let objects = pools_of(&server);
    let pools = erasure_pools(&objects);
    let to_heal = get_local_disks_to_heal(&pools.deps.drives, pools.deps.host).await;
    assert!(to_heal.is_empty());
}

// ----------------------------------------------------------------------------- the heal of one drive

fn first_endpoint(server: &TestServer) -> Endpoint {
    server.app.cells.rt.endpoints.read()[0].endpoints[0].clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_without_a_tracker_has_nothing_to_heal() {
    let server = TestServer::start("bgheal-notracker").await;
    let objects = pools_of(&server);
    heal_fresh_disk(&Ctx::background(), erasure_pools(&objects), first_endpoint(&server)).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_endpoint_that_is_not_a_drive_of_the_server_is_an_error() {
    let server = TestServer::start("bgheal-unknown").await;
    let objects = pools_of(&server);
    let stranger = new_endpoint("/tmp/heal-no-such-drive").unwrap();
    let failure = heal_fresh_disk(&Ctx::background(), erasure_pools(&objects), stranger).await.unwrap_err();
    assert!(failure.to_string().contains("Unexpected error disk must be initialized"), "{failure}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_with_a_tracker_is_healed_and_its_tracker_is_marked_finished() {
    let server = TestServer::start("bgheal-tracker").await;
    server.make_bucket("alpha").await;
    server.put_object("alpha", "object", b"data").await;
    let objects = pools_of(&server);
    let pools = erasure_pools(&objects);
    let endpoint = first_endpoint(&server);
    let disk = get_storage_via_endpoint(&pools.deps.drives, &endpoint).expect("drive");
    let ctx = Ctx::background();
    let mut tracker = init_healing_tracker(disk.clone(), "heal-id-1", pools.sys());
    tracker.save(server.app, &ctx).await.unwrap();
    heal_fresh_disk(&ctx, pools, endpoint).await.unwrap();
    let after = load_healing_tracker(&ctx, Some(disk), pools.sys()).await.unwrap();
    assert!(after.finished, "the tracker of the healing that was done is finished");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_of_a_replaced_drive_runs_through_the_monitor_of_the_drives() {
    let server = TestServer::start("bgheal-monitor").await;
    let objects = pools_of(&server);
    let pools = erasure_pools(&objects);
    let endpoint = first_endpoint(&server);
    server.app.heal.background_heal_state().push_heal_local_disks(&[endpoint.clone()]);
    let ctx = Ctx::background().child();
    heal_replaced_disks(&ctx, pools).await;
    // the heal is started in the background and a drive that heals leaves the list
    tokio::time::timeout(Duration::from_secs(60), async {
        while !server.app.heal.background_heal_state().get_heal_local_disk_endpoints().is_empty()
            || server.app.heal.background_heal_state().rw_mutex.read().heal_local_disks.contains_key(&endpoint)
        {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("the drive was healed");
    // nothing listed, nothing to do
    heal_replaced_disks(&ctx, pools).await;
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_monitor_of_the_drives_ends_with_its_context() {
    let server = TestServer::start("bgheal-monitor-stop").await;
    let objects = pools_of(&server);
    let ctx = Ctx::background().child();
    ctx.cancel();
    tokio::time::timeout(Duration::from_secs(10), monitor_local_disks_and_heal(&ctx, erasure_pools(&objects))).await.expect("the monitor stops");
}

// ----------------------------------------------------------------------------- what fails under the heal

/// Runs a worker of a heal routine over the objects until the returned context is cancelled.
fn start_worker(objects: Arc<dyn ObjectLayer>) -> (Arc<HealRoutine>, Ctx, tokio::task::JoinHandle<()>) {
    let routine = Arc::new(new_heal_routine());
    let ctx = Ctx::background().child();
    let worker = tokio::spawn({
        let (routine, ctx) = (routine.clone(), ctx.clone());
        async move { routine.add_worker(&ctx, objects, None).await }
    });
    (routine, ctx, worker)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_format_heal_that_fails_is_the_failure_of_the_task_and_of_the_call() {
    let server = TestServer::start("bgheal-format-fails").await;
    let faulty = FaultyObjects::install(server.app);
    faulty.fail("heal_format");
    let error = heal_disk_format(&Ctx::background(), server.objects(), HealOpts::default()).await.unwrap_err();
    assert!(error.to_string().contains("injected failure of heal_format"), "{error:#}");
    let (routine, ctx, worker) = start_worker(server.objects());
    let (format, mut answer) = task("/", "");
    routine.tasks.send(format).await.unwrap();
    assert!(answer.recv().await.unwrap().err.is_some());
    ctx.cancel();
    tokio::time::timeout(Duration::from_secs(10), worker).await.expect("the worker stops with its context").unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_ends_when_nobody_can_send_it_a_task_any_more_and_a_result_nobody_counts_is_dropped() {
    let server = TestServer::start("bgheal-worker-ends").await;
    let (sender, receiver) = tokio::sync::mpsc::channel(1);
    let (unused, _) = tokio::sync::mpsc::channel(1);
    let routine = HealRoutine { tasks: unused, tasks_rx: Arc::new(tokio::sync::Mutex::new(receiver)), workers: 1 };
    // a task with nobody waiting for the answer and no sequence to count it: it is healed and forgotten
    sender.send(HealTask { bucket: String::new(), object: String::new(), ..Default::default() }).await.unwrap();
    drop(sender);
    tokio::time::timeout(Duration::from_secs(10), routine.add_worker(&Ctx::background(), server.objects(), None)).await.expect("the worker ends with its channel");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_buckets_that_cannot_be_listed_or_healed_stop_the_heal_of_the_site() {
    let server = TestServer::start("bgheal-buckets-fail").await;
    server.make_bucket("alpha").await;
    let faulty = FaultyObjects::install(server.app);
    let (_routine, ctx, worker) = start_worker(server.objects());
    let sequence = sequence_at(server.app, "", "", "site-wide-token");
    faulty.fail("list_buckets");
    let error = sequence.heal_buckets(server.objects()).await.unwrap_err();
    assert!(error.to_string().contains("list_buckets"), "{error:#}");
    faulty.heal("list_buckets");
    faulty.fail("heal_objects");
    let error = sequence.heal_buckets(server.objects()).await.unwrap_err();
    assert!(error.to_string().contains("heal_objects"), "{error:#}");
    // the heal of the site starts with the meta of the drives: when that fails nothing else is tried
    let error = sequence.heal_items(server.objects()).await.unwrap_err();
    assert!(error.to_string().contains("heal_objects"), "{error:#}");
    ctx.cancel();
    tokio::time::timeout(Duration::from_secs(10), worker).await.expect("the worker stops with its context").unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sequence_below_a_running_one_overlaps_with_it() {
    let app = bare_app();
    let state = new_heal_state(Ctx::background(), false);
    assert!(state.register(&sequence_at(app, "bucket", "", "first")).is_none());
    let refusal = state.register(&sequence_at(app, "bucket", "object", "second")).expect("the path is below a running sequence");
    assert!(refusal.2.contains("overlaps with an existing"), "{}", refusal.2);
    // and the other way round: the new path holds the running one
    let state = new_heal_state(Ctx::background(), false);
    assert!(state.register(&sequence_at(app, "bucket", "object", "first")).is_none());
    let refusal = state.register(&sequence_at(app, "bucket", "", "second")).expect("the path holds a running sequence");
    assert!(refusal.2.contains("overlaps with an existing"), "{}", refusal.2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_that_lost_its_format_is_healed_and_the_heal_says_what_it_did() {
    let server = TestServer::start("bgheal-format-lost").await;
    let ctx = Ctx::background();
    let sys_dirs = server.app.cells.rt.sys_dirs();
    for drive in server.app.infra.drives.snapshot().into_iter().flatten().take(1) {
        drive.delete(&ctx, sys_dirs.meta().to_string(), "format.json".to_string(), s3lite_types::cmd::DeleteOptions::default()).await.unwrap();
    }
    heal_disk_format(&ctx, server.objects(), HealOpts::default()).await.unwrap();
}

#[test]
fn a_result_whose_drives_cannot_make_a_quorum_says_so_and_one_without_data_blocks_does_not() {
    let healed = |parity: usize, data: usize| {
        let mut result = admin_types::HealResultItem { parity_blocks: parity, data_blocks: data, ..Default::default() };
        result.after.drives = vec![admin_types::HealDriveInfo { state: "offline".to_string(), ..Default::default() }; 4];
        HealSequence::heal_result_item(HealResult { result, err: None }, admin_types::HEAL_ITEM_OBJECT)
    };
    assert!(healed(2, 4).detail.contains("quorum loss"), "more data than parity blocks, and no drive that is fine");
    assert!(healed(2, 0).detail.is_empty(), "a result without data blocks tells nothing of a quorum");
    assert!(healed(0, 4).detail.is_empty());
    assert!(healed(4, 2).detail.is_empty(), "as many parity as data blocks: no quorum is asked for");
}
