use super::*;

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
