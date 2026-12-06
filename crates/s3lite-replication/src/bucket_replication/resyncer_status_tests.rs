//! The resyncer of a node: which resyncs it registers and cancels, what it keeps in memory for
//! them, what it writes to the resync file of a bucket, and what it counts while a resync runs.
use super::*;
use crate::*;
use crate::bucket_replication::bucket_config_doubles_tests::{BucketConfigs, with_bucket_configs};
use crate::bucket_replication::object_doubles_tests::SourceObjects;
use crate::bucket_replication::target_workflow_tests::{ARN, OBJECT, app_with_events};
use crate::domain::kernel::pathx;
use crate::internal::bucket::replication;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::Arc;

const BUCKET: &str = "photos";
const RESET: &str = "reset-1";
const OTHER_ARN: &str = "arn:s3lite:replication::east:other-bucket";
/// The instant before which the resyncs of these tests copy the objects of a bucket.
const BEFORE: i64 = 1_700_000_000;

/// The resyncer of a node whose bucket configurations answer from the double.
fn resyncer() -> (&'static AppState, Arc<ReplicationResyncer>) {
    let (app, _notices) = app_with_events();
    with_bucket_configs(app, BucketConfigs::default());
    (app, Arc::new(newresyncer(app)))
}

/// The instant a resync of these tests resyncs up to.
fn stamp() -> Timestamp {
    Timestamp::from_unix(BEFORE, 0).expect("a date inside the range of a timestamp")
}

/// A request to resync the objects of `BUCKET` written before `BEFORE`.
fn opts(resync_id: &str) -> ResyncOpts {
    ResyncOpts { bucket: BUCKET.into(), arn: ARN.into(), resync_id: resync_id.into(), resync_before: stamp() }
}

/// The resync file of a bucket: the only object the status of a resync is written to.
fn resync_file(bucket: &str) -> String {
    pathx::join(&[BUCKET_META_PREFIX, bucket, REPLICATION_DIR, RESYNC_FILE_NAME])
}

/// How many times the resync status of `bucket` reached the drive.
fn writes_of(objects: &SourceObjects, bucket: &str) -> usize {
    let file = resync_file(bucket);
    objects.uploads.lock().unwrap().iter().filter(|(_, object, _)| *object == file).count()
}

/// The resync metrics of the process, so a folded result has somewhere to be counted.
pub(super) fn with_resync_metrics(app: &'static AppState) {
    app.repl.site_resync_metrics.svc_set(Some(Arc::new(SiteResyncMetrics {
        rw_mutex: parking_lot::RwLock::new(SiteResyncMetricsState::default()),
        repl: &app.repl,
        infra: &app.infra,
    })));
}

/// A bucket tracked with one target whose resync has the reset, the date and the status of `options`.
fn seed(resyncer: &ReplicationResyncer, options: &ResyncOpts, status: ResyncStatusType) {
    let state = TargetReplicationResyncStatus { resync_id: options.resync_id.clone(), resync_before_date: options.resync_before, resync_status: status, bucket: options.bucket.clone(), ..Default::default() };
    let mut bucket_status = new_bucket_resync_status(&options.bucket);
    bucket_status.targets_map.insert(options.arn.clone(), state);
    resyncer.status_map.lock().insert(options.bucket.clone(), bucket_status);
}

/// A bucket tracked with one target of the given reset and status.
fn seed_one(resyncer: &ReplicationResyncer, bucket: &str, arn: &str, resync_id: &str, status: ResyncStatusType) {
    let state = TargetReplicationResyncStatus { resync_id: resync_id.into(), resync_status: status, bucket: bucket.into(), ..Default::default() };
    let mut bucket_status = new_bucket_resync_status(bucket);
    bucket_status.targets_map.insert(arn.into(), state);
    resyncer.status_map.lock().insert(bucket.into(), bucket_status);
}

/// A bucket tracked with one target stamped `target_update` inside a bucket record stamped
/// `bucket_update`: those two stamps decide whether the periodic save has anything to write.
fn seed_stamps(resyncer: &ReplicationResyncer, bucket: &str, target_update: Timestamp, bucket_update: Timestamp) {
    let state = TargetReplicationResyncStatus { resync_id: RESET.into(), resync_status: RESYNC_STARTED, bucket: bucket.into(), last_update: target_update, ..Default::default() };
    let mut bucket_status = new_bucket_resync_status(bucket);
    bucket_status.last_update = bucket_update;
    bucket_status.targets_map.insert(ARN.into(), state);
    resyncer.status_map.lock().insert(bucket.into(), bucket_status);
}

/// The status a node keeps in memory for one target of a tracked bucket.
fn state_of(resyncer: &ReplicationResyncer, bucket: &str, arn: &str) -> TargetReplicationResyncStatus {
    let tracked = resyncer.status_map.lock();
    tracked.get(bucket).expect("the bucket is tracked").targets_map[arn].clone()
}

/// The replication config of a bucket with one rule for `arn` of the given status.
fn config_for(arn: &str, status: &str) -> replication::Config {
    replication::Config { rules: vec![replication::Rule { id: "reports".into(), status: status.into(), priority: 1, destination: replication::Destination { bucket: "replica-bucket".into(), arn: arn.into(), ..Default::default() }, ..Default::default() }], ..Default::default() }
}

#[tokio::test]
async fn only_the_resync_of_the_named_target_and_reset_is_registered() {
    let (_app, resyncer) = resyncer();
    let options = opts(RESET);
    seed(&resyncer, &options, RESYNC_PENDING);
    let parent = Ctx::background();
    let (run, cancel) = resyncer.register_resync(&parent, &options).await.expect("the resync of the tracked target and reset is registered");
    assert!(!run.is_cancelled(), "a registered resync starts live");
    cancel.cancel();
    assert!(run.is_cancelled(), "the context of the run and the handle given to the canceller share one cancellation");

    assert!(resyncer.register_resync(&parent, &options).await.is_none(), "the same resync is not registered twice while its cancel handle is still in the map");
    assert!(resyncer.register_resync(&parent, &opts("reset-2")).await.is_none(), "a resync under another reset is not the one this node tracks for the target");
    let other_target = ResyncOpts { arn: OTHER_ARN.into(), ..options.clone() };
    assert!(resyncer.register_resync(&parent, &other_target).await.is_none(), "a target the bucket does not resync has no run to register");
    let other_bucket = ResyncOpts { bucket: "movies".into(), ..options.clone() };
    assert!(resyncer.register_resync(&parent, &other_bucket).await.is_none(), "a bucket this node does not track has no resync to register");
}

#[tokio::test]
async fn a_resync_that_was_canceled_before_it_started_is_registered_canceled() {
    let (_app, resyncer) = resyncer();
    let options = opts(RESET);
    seed(&resyncer, &options, RESYNC_CANCELED);
    let (run, _cancel) = resyncer.register_resync(&Ctx::background(), &options).await.expect("a canceled resync is registered so the routine that starts it learns why it must stop");
    assert!(run.is_cancelled(), "the run of a canceled resync is born canceled");
    let cause = run.cause().expect("the cancellation of a resync carries its cause");
    assert!(cause.is::<ErrResyncCanceled>(), "the cause is the cancellation of that resync, not a timeout or a shutdown");
}

#[tokio::test]
async fn canceling_a_reset_cancels_the_resyncs_of_every_bucket_that_did_not_finish() {
    let (_app, resyncer) = resyncer();
    seed_one(&resyncer, BUCKET, ARN, RESET, RESYNC_PENDING);
    seed_one(&resyncer, "movies", ARN, RESET, RESYNC_STARTED);
    seed_one(&resyncer, "series", ARN, "reset-0", RESYNC_COMPLETED);
    let running = resyncer.register_resync(&Ctx::background(), &opts(RESET)).await.expect("the pending resync of the first bucket is registered");
    let series = ResyncOpts { bucket: "series".into(), resync_id: "reset-0".into(), ..opts(RESET) };
    let kept = resyncer.register_resync(&Ctx::background(), &series).await.expect("the resync of the other reset is registered");

    resyncer.cancel_resync_id(RESET).await;

    for bucket in [BUCKET, "movies"] {
        let tracked = resyncer.status_map.lock();
        let bucket_status = tracked.get(bucket).expect("the bucket is tracked");
        let state = &bucket_status.targets_map[ARN];
        assert_eq!(state.resync_status, RESYNC_CANCELED, "a resync of the reset that had not finished is canceled where it stands, in {bucket}");
        assert!(state.last_update > Timestamp::default(), "the cancellation stamps the target it canceled");
        assert_eq!(bucket_status.last_update, state.last_update, "the cancellation stamps the bucket record of that target too");
    }
    assert_eq!(state_of(&resyncer, "series", ARN).resync_status, RESYNC_COMPLETED, "a finished resync under another reset is left alone");
    assert!(running.0.is_cancelled(), "a run already registered for the reset is canceled with it");
    let cause = running.0.cause().expect("the cancellation of a run carries its cause");
    assert!(cause.is::<ErrResyncCanceled>());
    assert!(!kept.0.is_cancelled(), "the run of another reset keeps running");
}

#[tokio::test]
async fn the_status_of_a_resync_is_kept_in_memory_and_written_to_the_resync_file() {
    let (_app, resyncer) = resyncer();
    let objects = Arc::new(SourceObjects::default());
    let options = opts(RESET);

    let other_bucket = ResyncOpts { bucket: "movies".into(), ..options.clone() };
    assert_eq!(resyncer.mark_status(RESYNC_STARTED, &other_bucket, objects.clone() as Arc<dyn ObjectLayer>).await, NO_RESYNC, "a bucket this node does not track has no resync to mark");
    assert_eq!(resyncer.mark_status(RESYNC_STARTED, &opts("reset-2"), objects.clone() as Arc<dyn ObjectLayer>).await, NO_RESYNC, "a target whose resync is under another reset has no status to mark");
    assert_eq!(writes_of(&objects, BUCKET), 0, "a rejected mark never reaches the drive");

    seed(&resyncer, &options, RESYNC_PENDING);
    assert_eq!(resyncer.mark_status(RESYNC_STARTED, &options, objects.clone() as Arc<dyn ObjectLayer>).await, RESYNC_STARTED);
    let state = state_of(&resyncer, BUCKET, ARN);
    assert_eq!(state.resync_status, RESYNC_STARTED, "the status a node marks is the status it keeps in memory");
    assert!(state.last_update > Timestamp::default(), "the mark stamps the target it marked");
    assert_eq!(writes_of(&objects, BUCKET), 1, "the marked status is written to the resync file of the bucket");

    {
        let mut tracked = resyncer.status_map.lock();
        tracked.get_mut(BUCKET).expect("the bucket is tracked").targets_map.get_mut(ARN).expect("the target is tracked").resync_status = RESYNC_CANCELED;
    }
    assert_eq!(resyncer.mark_status(RESYNC_COMPLETED, &options, objects.clone() as Arc<dyn ObjectLayer>).await, RESYNC_CANCELED, "a cancellation that won the lock is never replaced by a stale completed result");
}

#[tokio::test]
async fn the_counts_of_a_resync_are_added_only_while_its_run_is_live() {
    let (_app, resyncer) = resyncer();
    let options = opts(RESET);
    let first = TargetReplicationResyncStatus { replicated_count: 3, replicated_size: 12, ..Default::default() };
    assert!(!resyncer.inc_stats(&first, &options).await, "a bucket this node does not track counts nothing");
    seed(&resyncer, &options, RESYNC_PENDING);
    assert!(!resyncer.inc_stats(&first, &opts("reset-2")).await, "a result of another reset is not added to this resync");
    assert!(resyncer.inc_stats(&first, &options).await, "the tracked resync of the target counts its objects");
    let second = TargetReplicationResyncStatus { replicated_count: 2, replicated_size: 6, object: OBJECT.into(), ..Default::default() };
    assert!(resyncer.inc_stats(&second, &options).await);
    let state = state_of(&resyncer, BUCKET, ARN);
    assert_eq!((state.replicated_count, state.replicated_size), (5, 18), "the counts of a resync add up over the objects it copied");
    assert_eq!(state.object, OBJECT, "the status of a resync remembers the last object it counted");

    {
        let mut tracked = resyncer.status_map.lock();
        tracked.get_mut(BUCKET).expect("the bucket is tracked").targets_map.get_mut(ARN).expect("the target is tracked").resync_status = RESYNC_CANCELED;
    }
    assert!(!resyncer.inc_stats(&first, &options).await, "a canceled resync counts nothing more");
    assert_eq!(state_of(&resyncer, BUCKET, ARN).replicated_count, 5, "the counts of a resync do not move after it was canceled");
}

#[tokio::test]
async fn the_results_the_workers_send_are_folded_into_the_status_of_the_bucket() {
    let (app, resyncer) = resyncer();
    let options = opts(RESET);
    seed(&resyncer, &options, RESYNC_STARTED);
    with_resync_metrics(app);

    let mut results = resyncer.new_resync_results(&options);
    {
        let sender = results.ch.clone().expect("the result channel of a resync is open while it runs");
        sender.send(TargetReplicationResyncStatus { replicated_count: 1, replicated_size: 40, object: OBJECT.into(), bucket: BUCKET.into(), ..Default::default() }).await.expect("the consumer of the resync takes the first result");
        sender.send(TargetReplicationResyncStatus { failed_count: 1, failed_size: 7, object: "year/other.csv".into(), bucket: BUCKET.into(), ..Default::default() }).await.expect("the channel is free again once that result was taken");
    }
    results.finish(&mut Vec::new(), &mut Vec::new()).await;

    let state = state_of(&resyncer, BUCKET, ARN);
    assert_eq!((state.replicated_count, state.replicated_size), (1, 40), "the result of a copied object is folded into the status of the bucket");
    assert_eq!((state.failed_count, state.failed_size), (1, 7), "the result of an object the target refused is folded as a failure");
    assert_eq!(state.object, "year/other.csv", "the folded status ends at the last object the resync reported");
}

#[tokio::test]
async fn a_result_of_a_run_that_was_canceled_is_not_folded_into_anything() {
    let (app, resyncer) = resyncer();
    let options = opts(RESET);
    seed(&resyncer, &options, RESYNC_CANCELED);
    with_resync_metrics(app);

    let mut results = resyncer.new_resync_results(&options);
    {
        let sender = results.ch.clone().expect("the result channel of a resync is open while it runs");
        sender.send(TargetReplicationResyncStatus { replicated_count: 1, replicated_size: 40, bucket: BUCKET.into(), ..Default::default() }).await.expect("a canceled resync still takes what its worker sends");
    }
    results.finish(&mut Vec::new(), &mut Vec::new()).await;

    let state = state_of(&resyncer, BUCKET, ARN);
    assert_eq!((state.replicated_count, state.replicated_size), (0, 0), "the counts of a canceled resync stay where the cancellation left them");
}

#[tokio::test]
async fn a_worker_delivers_its_result_only_while_the_run_is_live_and_somebody_waits() {
    let (_app, resyncer) = resyncer();
    let live = Ctx::background();
    let (waiting, mut received) = tokio::sync::mpsc::channel(1);
    assert!(resyncer.send_resync_result(&live, &waiting, TargetReplicationResyncStatus { replicated_count: 1, ..Default::default() }).await, "a live run hands its result to the consumer of the resync");
    assert_eq!(received.recv().await.expect("the consumer receives what the run delivered").replicated_count, 1);

    let stopped = Ctx::background();
    stopped.cancel();
    let (full, _receiver) = tokio::sync::mpsc::channel(1);
    full.send(TargetReplicationResyncStatus::default()).await.expect("the only place of the channel of this resync is taken");
    assert!(!resyncer.send_resync_result(&stopped, &full, TargetReplicationResyncStatus::default()).await, "a run that was canceled stops delivering instead of waiting for a place on a full channel");

    let (closed, receiver) = tokio::sync::mpsc::channel(1);
    drop(receiver);
    assert!(!resyncer.send_resync_result(&live, &closed, TargetReplicationResyncStatus::default()).await, "a result cannot be delivered once the consumer of the resync is gone");
}

#[tokio::test]
async fn the_trace_of_a_resynced_object_is_published_only_when_somebody_listens() {
    let (app, resyncer) = resyncer();
    let (heard_tx, mut heard_rx) = tokio::sync::mpsc::channel(8);
    let listening = Ctx::background();

    let trace = resyncer.trace(RESET, OBJECT);
    assert_eq!(app.tele.trace.num_subscribers(admin_types::TRACE_REPLICATION_RESYNC), 0, "nobody listens to the resync trace yet");
    trace(40, None);
    assert!(heard_rx.try_recv().is_err(), "a resync trace with no subscriber publishes nothing");

    app.tele.trace.subscribe(admin_types::TRACE_REPLICATION_RESYNC, heard_tx, listening.to_token(), None).expect("a test can subscribe to the trace bus of this process");
    trace(40, Some(&anyhow!("the target refused the version")));
    let heard = heard_rx.recv().await.expect("the resync of an object is traced once somebody listens");
    assert_eq!(heard.trace_type, admin_types::TRACE_REPLICATION_RESYNC);
    assert_eq!(heard.path, OBJECT, "the trace names the object the resync copied");
    assert_eq!(heard.bytes, 40, "the trace carries the size of that object");
    assert_eq!(heard.func_name, format!("replication.(resyncID={RESET})"), "the trace names the reset that copied it");
    assert_eq!(heard.error, "the target refused the version", "the failure a resync reports reaches the trace");
    listening.cancel();
}

#[tokio::test(start_paused = true)]
async fn the_resync_status_of_a_bucket_is_written_again_only_when_it_changed_or_is_unfinished() {
    let (_app, resyncer) = resyncer();
    let objects = Arc::new(SourceObjects::default());
    let object_api = objects.clone() as Arc<dyn ObjectLayer>;
    objects.refused_uploads.lock().unwrap().insert(resync_file("refused"));

    seed_stamps(&resyncer, "unfinished", *TIME_SENTINEL, Timestamp::default());
    seed_stamps(&resyncer, "both", *TIME_SENTINEL, stamp());
    seed_stamps(&resyncer, "fresh", stamp(), stamp());
    seed_stamps(&resyncer, "quiet", stamp(), Timestamp::default());
    seed_stamps(&resyncer, "refused", stamp(), stamp());

    let ctx = Ctx::background();
    let running = {
        let resyncer = resyncer.clone();
        let loop_ctx = ctx.clone();
        tokio::spawn(async move { resyncer.persist_to_disk(&loop_ctx, object_api).await })
    };
    tokio::time::sleep(RESYNC_TIME_INTERVAL * 2 + RESYNC_TIME_INTERVAL / 2).await;
    ctx.cancel();
    running.await.expect("the periodic save of the resync status ends with the context of the node");

    assert_eq!(writes_of(&objects, "quiet"), 0, "a finished resync whose status was never updated after the last save has nothing to write");
    assert_eq!(writes_of(&objects, "fresh"), 1, "a status with an update that was not saved yet is written once, and not again after it was saved");
    assert_eq!(writes_of(&objects, "unfinished"), 2, "a resync that has not finished is saved on every interval");
    assert_eq!(writes_of(&objects, "both"), 2, "an unfinished resync is saved on every interval even when its stats were already saved");
    assert_eq!(writes_of(&objects, "refused"), 2, "a status that could not be saved is tried again on the next interval instead of being marked as saved");
}

#[tokio::test]
async fn a_resync_starts_only_for_a_target_the_replication_config_of_the_bucket_names() {
    let (app, resyncer) = resyncer();
    let objects = Arc::new(SourceObjects::default());
    let object_api = objects.clone() as Arc<dyn ObjectLayer>;
    let ctx = Ctx::background();

    let no_bucket = ResyncOpts { bucket: String::new(), ..opts(RESET) };
    let error = resyncer.clone().start(&ctx, object_api.clone(), no_bucket).await.expect_err("a resync needs the bucket it resyncs");
    assert_eq!(error.to_string(), "bucket name is empty");

    let no_arn = ResyncOpts { arn: String::new(), ..opts(RESET) };
    let error = resyncer.clone().start(&ctx, object_api.clone(), no_arn).await.expect_err("a resync needs the target it resyncs to");
    assert_eq!(error.to_string(), "target ARN specified for resync is empty");

    let error = resyncer.clone().start(&ctx, object_api.clone(), opts(RESET)).await.expect_err("a bucket without a replication config has no target to resync to");
    assert!(s3lite_errkit::has(&error, &BucketReplicationConfigNotFound { bucket: BUCKET.into(), ..Default::default() }), "the caller is told which bucket has no replication config");

    with_bucket_configs(app, BucketConfigs::with_replication(BUCKET, config_for(ARN, replication::DISABLED)));
    let error = resyncer.clone().start(&ctx, object_api.clone(), opts(RESET)).await.expect_err("a disabled rule names no target to resync");
    assert_eq!(error.to_string(), format!("arn {ARN} specified for resync not found in replication config"));

    with_bucket_configs(app, BucketConfigs::with_replication(BUCKET, config_for(ARN, replication::ENABLED)));
    let options = opts(RESET);
    seed(&resyncer, &options, RESYNC_STARTED);
    let error = resyncer.clone().start(&ctx, object_api.clone(), options.clone()).await.expect_err("a resync already running for the target is not started a second time");
    assert_eq!(error.to_string(), format!("Resync of bucket {BUCKET} is already in progress for remote bucket {ARN}"));

    assert_eq!(writes_of(&objects, BUCKET), 0, "a resync that was refused writes no resync file for the bucket");
}

#[tokio::test]
async fn a_resync_of_a_bucket_that_was_never_registered_does_not_run() {
    let (_app, resyncer) = resyncer();
    let objects = Arc::new(SourceObjects::default());
    resyncer.resync_bucket(&Ctx::background(), objects.clone() as Arc<dyn ObjectLayer>, false, opts(RESET)).await;
    assert!(objects.uploads.lock().unwrap().is_empty(), "a resync that was not registered for the bucket copies nothing and writes nothing");
    assert!(resyncer.cancel_resyncs.lock().is_empty(), "a resync that was not registered leaves no cancel handle behind");
}

/// The start of a resync that the node has not tracked yet: what it reads from the drive of the
/// bucket first, what it records before any version is copied, and what it refuses when the drive
/// cannot be read.
use crate::bucket_replication::resync_replication::read_resync_meta;

#[tokio::test]
async fn a_resync_of_a_bucket_the_node_does_not_track_yet_is_read_from_the_drive_and_starts_pending() {
    let (app, resyncer) = resyncer();
    with_bucket_configs(app, BucketConfigs::with_replication(BUCKET, config_for(ARN, replication::ENABLED)));
    with_resync_metrics(app);
    let objects = Arc::new(SourceObjects::default());
    let object_api = objects.clone() as Arc<dyn ObjectLayer>;
    // The drive of the bucket already holds the resync of another target, as a node that was
    // resyncing before it stopped would have left it.
    let mut on_disk = new_bucket_resync_status(BUCKET);
    on_disk.targets_map.insert(OTHER_ARN.into(), TargetReplicationResyncStatus { resync_id: "reset-0".into(), resync_before_date: stamp(), resync_status: RESYNC_COMPLETED, bucket: BUCKET.into(), ..Default::default() });
    save_resync_status(&Ctx::background(), BUCKET, &on_disk, object_api.clone()).await.expect("the status of the resync that ended reached the drive");
    let file = resync_file(BUCKET);
    let written = objects.body_of(&file).expect("the status of a resync reached the drive");
    objects.store(ObjectInfo { name: file.clone(), ..Default::default() }, &written);

    let written_before = writes_of(&objects, BUCKET);
    resyncer.clone().start(&Ctx::background(), object_api, opts(RESET)).await.expect("the resync of a target the config of the bucket names starts");

    let state = state_of(&resyncer, BUCKET, ARN);
    assert_eq!(state.resync_status, RESYNC_PENDING, "a resync that starts waits for its run instead of claiming to have begun");
    assert_eq!((state.resync_id.as_str(), state.bucket.as_str()), (RESET, BUCKET));
    assert_eq!(state.resync_before_date, stamp(), "the resync copies what was written before the date the caller gave");
    assert!(state.start_time > Timestamp::default(), "the start of a resync is stamped");
    assert_eq!(state_of(&resyncer, BUCKET, OTHER_ARN).resync_status, RESYNC_COMPLETED, "the resync of the other target of the bucket, read from the drive, is kept and not started again");
    assert_eq!(writes_of(&objects, BUCKET), written_before + 1, "the status of the new resync is on the drive before its run begins");

    let mut saved = new_bucket_resync_status(BUCKET);
    read_resync_meta(&mut saved, &objects.body_of(&file).expect("the status of the started resync reached the drive")).expect("the resync file of the bucket reads back");
    assert_eq!(saved.targets_map[ARN].resync_status, RESYNC_PENDING, "a node coming up would find this resync waiting, not finished");
    assert_eq!(saved.targets_map[OTHER_ARN].resync_status, RESYNC_COMPLETED, "the resync that had finished is still recorded as finished");
}

#[tokio::test]
async fn a_resync_is_refused_when_the_resync_file_of_the_bucket_cannot_be_read() {
    let (app, resyncer) = resyncer();
    with_bucket_configs(app, BucketConfigs::with_replication(BUCKET, config_for(ARN, replication::ENABLED)));
    with_resync_metrics(app);
    let objects = Arc::new(SourceObjects::default());
    objects.unreadable.lock().unwrap().insert(resync_file(BUCKET));

    let error = resyncer.clone().start(&Ctx::background(), objects.clone() as Arc<dyn ObjectLayer>, opts(RESET)).await.expect_err("a node that cannot read the resync status of a bucket cannot start a resync in it");
    assert!(error.to_string().contains("cannot be read"), "the caller learns why: {error}");
    assert!(!resyncer.status_map.lock().contains_key(BUCKET), "a refused start tracks nothing for the bucket");
    assert_eq!(writes_of(&objects, BUCKET), 0, "a refused start writes no resync file");
}

#[tokio::test]
async fn a_resync_is_refused_when_its_status_cannot_be_written_to_the_drive() {
    let (app, resyncer) = resyncer();
    with_bucket_configs(app, BucketConfigs::with_replication(BUCKET, config_for(ARN, replication::ENABLED)));
    with_resync_metrics(app);
    let objects = Arc::new(SourceObjects::default());
    objects.refused_uploads.lock().unwrap().insert(resync_file(BUCKET));

    let error = resyncer.clone().start(&Ctx::background(), objects.clone() as Arc<dyn ObjectLayer>, opts(RESET)).await.expect_err("a node that cannot record the resync it is starting does not start it");
    assert_eq!(error.to_string(), "the target refused the upload", "the caller learns what the drive answered to the status of the new resync");
    assert_eq!(writes_of(&objects, BUCKET), 1, "the drive was asked exactly once for the status of the new resync");
    assert!(objects.body_of(&resync_file(BUCKET)).is_none(), "a status the drive refused leaves nothing behind");
    assert!(!resyncer.status_map.lock().contains_key(BUCKET), "a start whose status was refused tracks nothing for the bucket");
    assert!(resyncer.cancel_resyncs.lock().is_empty(), "a start whose status was refused spawns no resync run");
}

#[tokio::test]
async fn a_resync_is_refused_when_the_replication_config_of_the_bucket_cannot_be_read() {
    let (app, resyncer) = resyncer();
    with_bucket_configs(app, BucketConfigs { unreadable: vec![BUCKET.into()], ..Default::default() });
    let objects = Arc::new(SourceObjects::default());

    let error = resyncer.clone().start(&Ctx::background(), objects.clone() as Arc<dyn ObjectLayer>, opts(RESET)).await.expect_err("a node that cannot read the replication config of a bucket cannot resync it");
    assert!(s3lite_errkit::has(&error, &StorageError::FileCorrupt), "the failure of the drive is what the caller learns, not a bucket without a config: {error}");
    assert!(objects.uploads.lock().unwrap().is_empty(), "a bucket whose config cannot be read never gets a resync file");
    assert!(!resyncer.status_map.lock().contains_key(BUCKET), "nothing is tracked for a bucket whose config cannot be read");
    assert!(resyncer.cancel_resyncs.lock().is_empty(), "a bucket whose config cannot be read spawns no resync run");
}

#[tokio::test]
async fn canceling_a_reset_leaves_a_resync_that_already_finished_where_it_stands() {
    let (_app, resyncer) = resyncer();
    seed_one(&resyncer, BUCKET, ARN, RESET, RESYNC_COMPLETED);
    let before = state_of(&resyncer, BUCKET, ARN);

    resyncer.cancel_resync_id(RESET).await;

    let state = state_of(&resyncer, BUCKET, ARN);
    assert_eq!(state.resync_status, RESYNC_COMPLETED, "a resync that finished has nothing left to cancel, even when it carries the reset being canceled");
    assert_eq!(state.last_update, before.last_update, "the record of a finished resync is not stamped by a cancel that did not apply to it");
}

#[tokio::test]
async fn a_status_marked_under_another_reset_is_refused_for_a_target_this_node_tracks() {
    let (_app, resyncer) = resyncer();
    let objects = Arc::new(SourceObjects::default());
    seed_one(&resyncer, BUCKET, ARN, "reset-0", RESYNC_STARTED);

    assert_eq!(resyncer.mark_status(RESYNC_STARTED, &opts(RESET), objects.clone() as Arc<dyn ObjectLayer>).await, NO_RESYNC, "the run of a new reset cannot mark the status the resync of an older reset still owns");
    assert_eq!(state_of(&resyncer, BUCKET, ARN).resync_status, RESYNC_STARTED, "the status of the older reset is left exactly as it was");
    assert_eq!(writes_of(&objects, BUCKET), 0, "a refused mark writes no resync file");
}

#[tokio::test]
async fn a_resync_that_finished_is_started_again_under_a_new_reset() {
    let (app, resyncer) = resyncer();
    with_bucket_configs(app, BucketConfigs::with_replication(BUCKET, config_for(ARN, replication::ENABLED)));
    with_resync_metrics(app);
    let objects = Arc::new(SourceObjects::default());
    seed_one(&resyncer, BUCKET, ARN, "reset-0", RESYNC_COMPLETED);

    resyncer.clone().start(&Ctx::background(), objects.clone() as Arc<dyn ObjectLayer>, opts(RESET)).await.expect("a target whose resync finished can be resynced again");

    let state = state_of(&resyncer, BUCKET, ARN);
    assert_eq!(state.resync_status, RESYNC_PENDING, "the new resync waits for its run instead of leaning on the finished one");
    assert_eq!((state.resync_id.as_str(), state.bucket.as_str()), (RESET, BUCKET), "the new reset owns the status of this target now");
    assert_eq!(state_of(&resyncer, BUCKET, ARN).resync_before_date, stamp(), "the new resync copies what was written before the date of its own request");
}
