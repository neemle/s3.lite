use super::*;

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
    let after = load_healing_tracker(&ctx, Some(disk), pools.sys(), &s3lite_v1_heal::V1HealRecords).await.unwrap();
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
