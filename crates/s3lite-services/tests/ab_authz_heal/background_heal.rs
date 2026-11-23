//! The background heal routine: its workers and tasks, the throttle on the HTTP load, the heal of a replaced drive and the
//! start of the automatic healing of a server.
use s3lite_batch::batch_policy_port::BatchPolicySnapshotHandle;
use s3lite_heal::{
    HealDoneCh, HealResult, HealSequence, HealSequenceState, HealSequenceStatus, HealTask,
    active_listeners, current_httpio, heal_disk_format, init_background_healing, new_heal_routine,
    wait_for_low_http_req, wait_for_low_io,
};
use s3lite_heal::heal_ports::HealSlots;
use s3lite_ilm::ExpiryOp;
use s3lite_pool_admin::{
    get_local_disks_to_heal, heal_fresh_disk, heal_replaced_disks, init_auto_heal,
    monitor_local_disks_and_heal,
};
use s3lite_pools::HealingTrackerPersist;
use s3lite_pools::erasure_server_pool::ErasureServerPools;
use s3lite_ports::cmd::healing_tracker::{init_healing_tracker, load_healing_tracker};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_replication::bucket_replication::ReplicationWorkerOperation;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{AppState, BucketMetadataStore, ObjectIO, get_storage_via_endpoint, pools};
use s3lite_service_core::cmd::hub_ports::TierConfigEditing;
use s3lite_sysio::disk;
use s3lite_types::cmd::endpoint;
use s3lite_types::cmd::endpoint::{Endpoint, new_endpoint};
use s3lite_types::cmd::storage_errors::StorageError;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::{self, HealOpts};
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
    let ctx = Ctx::background().child();
    let (sender, receiver) = tokio::sync::mpsc::channel(1);
    Arc::new(HealSequence {
        bucket: String::new(),
        object: String::new(),
        report_progress: true,
        start_time: s3lite_time::Timestamp::now(),
        client_token: "0000-0000-0000-0000".to_string(),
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
    wait_for_low_io(0, Duration::from_secs(5), || 100).await;
    wait_for_low_io(-1, Duration::from_secs(5), || 100).await;
    wait_for_low_io(10, Duration::from_secs(5), || 3).await;
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_waits_while_the_load_is_high_but_at_most_the_given_time() {
    let checks = AtomicI64::new(0);
    let started = Instant::now();
    wait_for_low_io(5, Duration::from_millis(250), || {
        checks.fetch_add(1, Ordering::SeqCst);
        9
    })
    .await;
    let waited = started.elapsed();
    assert!(waited >= Duration::from_millis(250) && waited < Duration::from_secs(3), "{waited:?}");
    assert!(checks.load(Ordering::SeqCst) >= 3);

    // a wait shorter than one tick sleeps for it and returns
    let started = Instant::now();
    wait_for_low_io(5, Duration::from_millis(30), || 9).await;
    assert!(started.elapsed() < Duration::from_secs(1));
    // no time to wait at all
    wait_for_low_io(5, Duration::ZERO, || 9).await;

    // the load drops while the heal waits
    let remaining = AtomicI64::new(3);
    wait_for_low_io(5, Duration::from_secs(10), || if remaining.fetch_sub(1, Ordering::SeqCst) > 0 { 9 } else { 1 }).await;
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
    // SAFETY: the variable is private to this test, which is the only one of the binary that reads it.
    unsafe { std::env::set_var("_S3LITE_HEAL_WORKERS", "3") };
    assert_eq!(new_heal_routine().workers, 3);
    unsafe { std::env::set_var("_S3LITE_HEAL_WORKERS", "0") };
    assert_eq!(new_heal_routine().workers, 4, "zero workers is not a choice");
    unsafe { std::env::set_var("_S3LITE_HEAL_WORKERS", "many") };
    assert!(new_heal_routine().workers >= 1, "an invalid value is logged and ignored");
    unsafe { std::env::remove_var("_S3LITE_HEAL_WORKERS") };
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
    // SAFETY: the variable is private to this test, which is the only one of the binary that sets it.
    unsafe { std::env::set_var("_S3LITE_AUTO_DRIVE_HEALING", "off") };
    init_auto_heal(&ctx, server.objects()).await;
    assert!(server.app.heal.background_heal_state().get_heal_local_disk_endpoints().is_empty());
    unsafe { std::env::set_var("_S3LITE_AUTO_DRIVE_HEALING", "on") };
    init_auto_heal(&ctx, server.objects()).await;
    unsafe { std::env::remove_var("_S3LITE_AUTO_DRIVE_HEALING") };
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
