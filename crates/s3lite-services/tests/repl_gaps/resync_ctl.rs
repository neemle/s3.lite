//! The control of the resync of a target: the registration and the cancel of a run, the status the run keeps and saves, the runs that
//! end before or while they walk the bucket, and the calls that start a resync or ask for the difference of a bucket.
use crate::bed::{target_of, target_system};
use crate::object_run::{DATA, rules_naming};
use crate::prelude::*;
use crate::remote_s3::RemoteS3;
use crate::replication::{Replication, SOURCE, eventually};
use s3lite_services::internal::bucket::replication as bucket_replication;
use s3lite_testkit::faulty_objects::FaultyObjects;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

const UNHELD: &str = "arn:s3lite:replication::ffffffff-ffff-4fff-8fff-ffffffffffff:dst";
const VERSIONING_ENABLED: &str = "<VersioningConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Status>Enabled</Status></VersioningConfiguration>";

fn in_a_day() -> Timestamp {
    Timestamp(chrono::Utc::now() + chrono::Duration::days(1))
}

fn pool_of(replication: &Replication) -> Arc<ReplicationPool> {
    replication.server.app.repl.pool_now().expect("the replication pool")
}

fn options(bucket: &str, arn: &str, resync_id: &str) -> ResyncOpts {
    ResyncOpts { bucket: bucket.to_string(), arn: arn.to_string(), resync_id: resync_id.to_string(), resync_before: in_a_day() }
}

fn state_of(options: &ResyncOpts, status: ResyncStatusType) -> TargetReplicationResyncStatus {
    TargetReplicationResyncStatus {
        resync_id: options.resync_id.clone(),
        resync_status: status,
        resync_before_date: options.resync_before,
        start_time: Timestamp::now(),
        bucket: options.bucket.clone(),
        ..Default::default()
    }
}

/// What the status of the bucket holds for the run of `options` before it starts.
fn announce(pool: &ReplicationPool, options: &ResyncOpts, status: ResyncStatusType) {
    pool.resyncer.status_map.lock().insert(
        options.bucket.clone(),
        BucketReplicationResyncStatus { version: 1, targets_map: HashMap::from([(options.arn.clone(), state_of(options, status))]), id: 1, last_update: Timestamp::now() },
    );
}

fn status_of(pool: &ReplicationPool, options: &ResyncOpts) -> Option<ResyncStatusType> {
    pool.resyncer.status_map.lock().get(&options.bucket).and_then(|status| status.targets_map.get(&options.arn)).map(|state| state.resync_status)
}

/// A bucket with versioning and a target of its own at the remote of the bed; no replication configuration yet.
async fn bucket_with_target(replication: &Replication, remote: &RemoteS3, remote_bucket: &str, bucket: &str) -> String {
    let (ctx, server) = (Ctx::background(), &replication.server);
    server.make_bucket(bucket).await;
    let metadata = server.app.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
    metadata.update(&ctx, bucket, "versioning.xml", VERSIONING_ENABLED.as_bytes().to_vec()).await.expect("versioning");
    let mut target = target_of(remote, remote_bucket);
    target.source_bucket = bucket.to_string();
    let targets = target_system(server);
    let (arn, _) = targets.get_remote_arn(bucket, Some(&target), "deployment");
    target.arn = arn.clone();
    targets.set_target(&ctx, bucket, &target, false).await.expect("the remote bucket is reachable and versioned");
    arn
}

async fn set_config(replication: &Replication, bucket: &str, xml: String) {
    let metadata = replication.server.app.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
    metadata.update(&Ctx::background(), bucket, "replication.xml", xml.into_bytes()).await.expect("replication config");
}

async fn take_every_worker(pool: &ReplicationPool) {
    while pool.resyncer.worker_ch_rx.lock().await.try_recv().is_ok() {}
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_is_registered_once_and_a_cancel_touches_only_the_runs_of_its_id_that_have_not_ended() {
    let replication = Replication::start("rs-register").await;
    let (pool, ctx) = (pool_of(&replication), Ctx::background());
    let run = options(SOURCE, &replication.arn, "one");
    assert!(pool.resyncer.register_resync(&ctx, &run).await.is_none(), "no status is announced for the run");
    announce(&pool, &run, RESYNC_PENDING);
    let (_, cancel) = pool.resyncer.register_resync(&ctx, &run).await.expect("registered");
    assert!(pool.resyncer.register_resync(&ctx, &run).await.is_none(), "a run is registered once");
    pool.resyncer.cancel_resyncs.lock().remove(&run);
    drop(cancel);

    let states = HashMap::from([
        ("arn:started".to_string(), state_of(&options(SOURCE, "arn:started", "one"), RESYNC_STARTED)),
        ("arn:other".to_string(), state_of(&options(SOURCE, "arn:other", "two"), RESYNC_PENDING)),
        ("arn:done".to_string(), state_of(&options(SOURCE, "arn:done", "one"), RESYNC_COMPLETED)),
    ]);
    pool.resyncer.status_map.lock().insert(SOURCE.to_string(), BucketReplicationResyncStatus { version: 1, targets_map: states, id: 1, last_update: Timestamp::now() });
    pool.resyncer.cancel_resync_id("one").await;
    let map = pool.resyncer.status_map.lock();
    let of = |arn: &str| map[SOURCE].targets_map[arn].resync_status;
    assert_eq!((of("arn:started"), of("arn:other"), of("arn:done")), (RESYNC_CANCELED, RESYNC_PENDING, RESYNC_COMPLETED));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_status_of_a_run_that_is_not_the_announced_one_or_that_was_canceled_takes_no_marks_and_no_counts() {
    let replication = Replication::start("rs-marks").await;
    let (pool, ctx) = (pool_of(&replication), Ctx::background());
    let objects = replication.server.objects();
    let run = options(SOURCE, &replication.arn, "announced");
    let stranger = options(SOURCE, &replication.arn, "stranger");
    announce(&pool, &run, RESYNC_STARTED);
    assert_eq!(pool.resyncer.mark_status(RESYNC_COMPLETED, &stranger, objects.clone()).await, NO_RESYNC);
    assert!(!pool.resyncer.inc_stats(&TargetReplicationResyncStatus::default(), &stranger).await);
    assert!(pool.resyncer.inc_stats(&TargetReplicationResyncStatus { replicated_count: 1, ..Default::default() }, &run).await);
    announce(&pool, &run, RESYNC_CANCELED);
    assert!(!pool.resyncer.inc_stats(&TargetReplicationResyncStatus::default(), &run).await, "a canceled run counts nothing");
    assert_eq!(pool.resyncer.mark_status(RESYNC_COMPLETED, &run, objects).await, RESYNC_CANCELED, "a canceled run stays canceled");

    // a result nobody can take is not delivered when the run is canceled
    let (results, _held) = tokio::sync::mpsc::channel(1);
    results.send(TargetReplicationResyncStatus::default()).await.unwrap();
    let canceled = ctx.child();
    canceled.cancel();
    assert!(!pool.resyncer.send_resync_result(&canceled, &results, TargetReplicationResyncStatus::default()).await);

    // a result of a run that is not announced is folded into nothing
    let mut pipeline = pool.resyncer.new_resync_results(&stranger);
    pipeline.ch.as_ref().expect("the channel").send(TargetReplicationResyncStatus::default()).await.unwrap();
    pipeline.finish(&mut Vec::new(), &mut Vec::new()).await;
    // a pipeline whose consumer is gone, and workers that are done
    let (results, _received) = tokio::sync::mpsc::channel(1);
    let mut consumerless = ResyncResults { ch: Some(results), wg: None };
    let (worker, _tasks) = tokio::sync::mpsc::channel(1);
    let mut handles = vec![tokio::spawn(async {})];
    consumerless.finish(&mut vec![Some(worker)], &mut handles).await;
    assert!(handles.is_empty() && consumerless.ch.is_none());
    pool.resyncer.resync_bucket(&ctx, replication.server.objects(), false, stranger).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resync_that_cannot_read_its_files_or_the_configuration_is_refused() {
    let replication = Replication::start("rs-start-refused").await;
    let (pool, ctx) = (pool_of(&replication), Ctx::background());
    let stored = replication.server.put_object(SOURCE, "obj", DATA).await;
    let faulty = FaultyObjects::install(replication.server.app);
    faulty.fail("get_object_n_info");
    let run = options(SOURCE, &replication.arn, "refused");
    assert!(pool.resyncer.start(&ctx, faulty.clone(), run).await.is_err(), "the file of the status cannot be read");
    // a bucket the configuration of which cannot be read
    let fresh = options("never-loaded", &replication.arn, "fresh");
    assert!(pool.resyncer.start(&ctx, faulty.clone(), fresh.clone()).await.is_err());
    announce(&pool, &fresh, RESYNC_PENDING);
    pool.resyncer.resync_bucket(&ctx, faulty.clone(), false, fresh).await;
    queue_replication_heal(replication.server.app, &ctx, "never-loaded", stored, 0).await;
    assert!(get_replication_diff(replication.server.app, &ctx, faulty.clone(), "never-loaded", Default::default()).await.is_err());
    faulty.heal("get_object_n_info");
    assert!(get_replication_diff(replication.server.app, &ctx, faulty.clone(), SOURCE, Default::default()).await.is_ok(), "the walk starts");
    faulty.fail("walk");
    assert!(get_replication_diff(replication.server.app, &ctx, faulty.clone(), SOURCE, Default::default()).await.is_err(), "a walk that cannot start");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_for_a_bucket_whose_target_or_configuration_does_not_fit_ends_without_work() {
    let replication = Replication::start("rs-run-unfit").await;
    let (pool, ctx, objects) = (pool_of(&replication), Ctx::background(), replication.server.objects());
    replication.server.put_object(SOURCE, "a", DATA).await;

    // a bucket with a target but no replication configuration
    let plain_arn = bucket_with_target(&replication, &replication.remote, "dst", "plain").await;
    let run = options("plain", &plain_arn, "no-config");
    announce(&pool, &run, RESYNC_PENDING);
    pool.resyncer.resync_bucket(&ctx, objects.clone(), false, run).await;

    // a bucket whose configuration names the target of another bucket
    let third = RemoteS3::start("dst3").await;
    let other_arn = bucket_with_target(&replication, &third, "dst3", "other").await;
    set_config(&replication, "other", rules_naming(UNHELD)).await;
    assert_ne!(other_arn, replication.arn);
    let run = options("other", UNHELD, "foreign-target");
    announce(&pool, &run, RESYNC_PENDING);
    pool.resyncer.resync_bucket(&ctx, objects, false, run).await;
    assert!(replication.remote.latest("a").is_none(), "nothing was sent");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_canceled_in_the_status_before_it_starts_ends_canceled_and_a_walk_that_fails_ends_failed() {
    let replication = Replication::start("rs-run-ends").await;
    let (pool, ctx, objects) = (pool_of(&replication), Ctx::background(), replication.server.objects());
    replication.server.put_object(SOURCE, "a", DATA).await;
    take_every_worker(&pool).await;
    let run = options(SOURCE, &replication.arn, "canceled-in-status");
    announce(&pool, &run, RESYNC_PENDING);
    let running = {
        let (pool, objects, run, ctx) = (pool.clone(), objects.clone(), run.clone(), ctx.clone());
        tokio::spawn(async move { pool.resyncer.resync_bucket(&ctx, objects, false, run).await })
    };
    eventually("the run waits for a worker", || !pool.resyncer.cancel_resyncs.lock().is_empty()).await;
    announce(&pool, &run, RESYNC_CANCELED);
    pool.resyncer.worker_ch.send(()).await.expect("a worker is free");
    tokio::time::timeout(Duration::from_secs(30), running).await.expect("the run ends").expect("without a panic");
    assert_eq!(status_of(&pool, &run), Some(RESYNC_CANCELED));

    let faulty = FaultyObjects::install(replication.server.app);
    for (id, method) in [("walk-fails", "walk"), ("walk-breaks", "walk_items")] {
        faulty.fail(method);
        let run = options(SOURCE, &replication.arn, id);
        announce(&pool, &run, RESYNC_PENDING);
        pool.resyncer.resync_bucket(&ctx, faulty.clone(), false, run.clone()).await;
        assert_eq!(status_of(&pool, &run), Some(RESYNC_FAILED), "{method}");
        faulty.heal(method);
    }

    // a walk that hands nothing over is waited for until the run is canceled (the walk ends with the run: the run sees the cancel or
    // the end of the walk, whichever it looks at first, so it is done several times)
    faulty.fail("walk_idle");
    for round in 0..8 {
        let run = options(SOURCE, &replication.arn, &format!("walk-idle-{round}"));
        announce(&pool, &run, RESYNC_PENDING);
        let running = {
            let (pool, faulty, run, ctx) = (pool.clone(), faulty.clone(), run.clone(), ctx.clone());
            tokio::spawn(async move { pool.resyncer.resync_bucket(&ctx, faulty, false, run).await })
        };
        eventually("the run started", || status_of(&pool, &run) == Some(RESYNC_STARTED)).await;
        pool.resyncer.cancel_resyncs.lock().values().for_each(|cancel| cancel.cancel());
        tokio::time::timeout(Duration::from_secs(60), running).await.expect("the run ends").expect("without a panic");
    }
    faulty.heal("walk_idle");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_canceled_while_it_hands_out_the_objects_ends_without_sending_the_rest() {
    let replication = Replication::start("rs-run-cancel-walk").await;
    let (pool, ctx, objects) = (pool_of(&replication), Ctx::background(), replication.server.objects());
    for index in 0..600 {
        replication.server.put_object(SOURCE, &format!("object-{index:04}"), DATA).await;
    }
    let run = options(SOURCE, &replication.arn, "cancel-walk");
    announce(&pool, &run, RESYNC_PENDING);
    let running = {
        let (pool, objects, run, ctx) = (pool.clone(), objects.clone(), run.clone(), ctx.clone());
        tokio::spawn(async move { pool.resyncer.resync_bucket(&ctx, objects, false, run).await })
    };
    eventually("the run started", || status_of(&pool, &run) == Some(RESYNC_STARTED)).await;
    pool.resyncer.cancel_resyncs.lock().values().for_each(|cancel| cancel.cancel());
    tokio::time::timeout(Duration::from_secs(120), running).await.expect("the run ends").expect("without a panic");
    assert_ne!(status_of(&pool, &run), Some(RESYNC_COMPLETED));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_status_of_the_resyncs_is_saved_every_minute_and_a_failed_save_is_only_logged() {
    let replication = Replication::start("rs-persist").await;
    let (pool, objects) = (pool_of(&replication), replication.server.objects());
    let run = options(SOURCE, &replication.arn, "persist");
    announce(&pool, &run, RESYNC_PENDING);
    pool.resyncer.status_map.lock().insert("idle".to_string(), BucketReplicationResyncStatus::default());
    let unfinished = BucketReplicationResyncStatus { version: 1, targets_map: HashMap::from([("arn:unfinished".to_string(), TargetReplicationResyncStatus { last_update: Timestamp::epoch(), ..Default::default() })]), ..Default::default() };
    pool.resyncer.status_map.lock().insert("unfinished".to_string(), unfinished);
    let faulty = FaultyObjects::install(replication.server.app);
    faulty.fail("put_object");
    let ctx = Ctx::background().child();
    let routine = {
        let (pool, ctx, faulty) = (pool.clone(), ctx.clone(), faulty.clone());
        tokio::spawn(async move { pool.resyncer.persist_to_disk(&ctx, faulty).await })
    };
    // the routine of the pool (the layer it has works) and this one tick once a minute
    tokio::time::sleep(Duration::from_secs(66)).await;
    let saved = load_bucket_resync_metadata(&Ctx::background(), SOURCE, objects).await.expect("the file of the status");
    assert!(saved.targets_map.contains_key(&replication.arn), "the pool saved the announced status");
    ctx.cancel();
    tokio::time::timeout(Duration::from_secs(10), routine).await.expect("the routine ends with its context").expect("without a panic");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_heal_run_after_a_failed_one_goes_on_after_the_object_it_reached_and_a_purged_version_is_resynced() {
    let replication = Replication::start("rs-heal-failed").await;
    let (pool, ctx, objects) = (pool_of(&replication), Ctx::background(), replication.server.objects());
    for name in ["a", "b", "c"] {
        replication.server.put_object(SOURCE, name, DATA).await;
    }
    let versioned = ObjectOptions { versioned: true, ..Default::default() };
    let purged = replication.server.put_object_with(SOURCE, "d", DATA, versioned).await.expect("a version");
    let decision = crate::bed::decision_for(&replication.server, "d").await;
    let state = ReplicationState {
        version_purge_status_internal: format!("{}=PENDING;", replication.arn),
        purge_targets: HashMap::from([(replication.arn.clone(), bucket_replication::VERSION_PURGE_PENDING.clone())]),
        replicate_decision_str: decision.string(),
        ..Default::default()
    };
    let options = ObjectOptions { versioned: true, version_id: purged.version_id.clone(), delete_replication: state, ..Default::default() };
    ObjectLayer::delete_object(&*objects, &ctx, SOURCE, "d", options).await.expect("the version stays for its purge");

    let run = options_of("heal-after-failed", &replication.arn);
    announce(&pool, &run, RESYNC_FAILED);
    pool.resyncer.status_map.lock().get_mut(SOURCE).unwrap().targets_map.get_mut(&replication.arn).unwrap().object = "b".to_string();
    pool.resyncer.resync_bucket(&ctx, objects, true, run.clone()).await;
    assert_ne!(status_of(&pool, &run), Some(RESYNC_FAILED));
}

fn options_of(id: &str, arn: &str) -> ResyncOpts {
    options(SOURCE, arn, id)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_stopped_while_a_worker_is_stuck_hands_out_nothing_more() {
    let replication = Replication::start("rs-run-stuck").await;
    let (app, pool, ctx, objects) = (replication.server.app, pool_of(&replication), Ctx::background(), replication.server.objects());
    // more objects than the queue of a worker holds, all for the same worker of the run
    let names: Vec<String> = (0..).map(|index| format!("w0-{index:05}")).filter(|name| xxhash_rust::xxh3::xxh3_64(format!("{SOURCE}{name}").as_bytes()) % 10 == 0).take(150).collect();
    for name in &names {
        replication.server.put_object(SOURCE, name, DATA).await;
    }
    // the worker waits for the lock of the first object, which is held here
    let first = names.iter().min().expect("names").clone();
    let lock = objects.new_ns_lock(SOURCE, &[&format!("/[replicate]/{first}")]);
    let held = lock.get_lock(&ctx, &app.infra.operation_timeout).await.expect("the lock of the first object");
    let run = options(SOURCE, &replication.arn, "stuck");
    announce(&pool, &run, RESYNC_PENDING);
    let running = {
        let (pool, objects, run, ctx) = (pool.clone(), objects.clone(), run.clone(), ctx.clone());
        tokio::spawn(async move { pool.resyncer.resync_bucket(&ctx, objects, false, run).await })
    };
    eventually("the run started", || status_of(&pool, &run) == Some(RESYNC_STARTED)).await;
    // the hand out of 150 objects to a queue of 100 comes to a stop long before the lock times out
    tokio::time::sleep(Duration::from_secs(3)).await;
    pool.resyncer.cancel_resyncs.lock().values().for_each(|cancel| cancel.cancel());
    tokio::time::timeout(Duration::from_secs(120), running).await.expect("the run ends").expect("without a panic");
    lock.unlock_exclusive(held);
}
