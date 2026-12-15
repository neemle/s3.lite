use super::*;

pub(super) const BUCKET: &str = "photos";
pub(super) const RESET: &str = "reset-1";
pub(super) const OTHER_ARN: &str = "arn:s3lite:replication::east:other-bucket";
/// The instant before which the resyncs of these tests copy the objects of a bucket.
const BEFORE: i64 = 1_700_000_000;

/// The resyncer of a node whose bucket configurations answer from the double.
pub(super) fn resyncer() -> (&'static AppState, Arc<ReplicationResyncer>) {
    let (app, _notices) = app_with_events();
    with_bucket_configs(app, BucketConfigs::default());
    (app, Arc::new(newresyncer(app)))
}

/// The instant a resync of these tests resyncs up to.
pub(super) fn stamp() -> Timestamp {
    Timestamp::from_unix(BEFORE, 0).expect("a date inside the range of a timestamp")
}

/// A request to resync the objects of `BUCKET` written before `BEFORE`.
pub(super) fn opts(resync_id: &str) -> ResyncOpts {
    ResyncOpts { bucket: BUCKET.into(), arn: ARN.into(), resync_id: resync_id.into(), resync_before: stamp() }
}

/// The resync file of a bucket: the only object the status of a resync is written to.
pub(super) fn resync_file(bucket: &str) -> String {
    pathx::join(&[BUCKET_META_PREFIX, bucket, REPLICATION_DIR, RESYNC_FILE_NAME])
}

/// How many times the resync status of `bucket` reached the drive.
pub(super) fn writes_of(objects: &SourceObjects, bucket: &str) -> usize {
    let file = resync_file(bucket);
    objects.uploads.lock().unwrap().iter().filter(|(_, object, _)| *object == file).count()
}

/// The resync metrics of the process, so a folded result has somewhere to be counted.
pub(in super::super) fn with_resync_metrics(app: &'static AppState) {
    app.repl.site_resync_metrics.svc_set(Some(Arc::new(SiteResyncMetrics {
        rw_mutex: parking_lot::RwLock::new(SiteResyncMetricsState::default()),
        repl: &app.repl,
        infra: &app.infra,
    })));
}

/// A bucket tracked with one target whose resync has the reset, the date and the status of `options`.
pub(super) fn seed(resyncer: &ReplicationResyncer, options: &ResyncOpts, status: ResyncStatusType) {
    let state = TargetReplicationResyncStatus { resync_id: options.resync_id.clone(), resync_before_date: options.resync_before, resync_status: status, bucket: options.bucket.clone(), ..Default::default() };
    let mut bucket_status = new_bucket_resync_status(&options.bucket);
    bucket_status.targets_map.insert(options.arn.clone(), state);
    resyncer.status_map.lock().insert(options.bucket.clone(), bucket_status);
}

/// A bucket tracked with one target of the given reset and status.
pub(super) fn seed_one(resyncer: &ReplicationResyncer, bucket: &str, arn: &str, resync_id: &str, status: ResyncStatusType) {
    let state = TargetReplicationResyncStatus { resync_id: resync_id.into(), resync_status: status, bucket: bucket.into(), ..Default::default() };
    let mut bucket_status = new_bucket_resync_status(bucket);
    bucket_status.targets_map.insert(arn.into(), state);
    resyncer.status_map.lock().insert(bucket.into(), bucket_status);
}

/// A bucket tracked with one target stamped `target_update` inside a bucket record stamped
/// `bucket_update`: those two stamps decide whether the periodic save has anything to write.
pub(super) fn seed_stamps(resyncer: &ReplicationResyncer, bucket: &str, target_update: Timestamp, bucket_update: Timestamp) {
    let state = TargetReplicationResyncStatus { resync_id: RESET.into(), resync_status: RESYNC_STARTED, bucket: bucket.into(), last_update: target_update, ..Default::default() };
    let mut bucket_status = new_bucket_resync_status(bucket);
    bucket_status.last_update = bucket_update;
    bucket_status.targets_map.insert(ARN.into(), state);
    resyncer.status_map.lock().insert(bucket.into(), bucket_status);
}

/// The status a node keeps in memory for one target of a tracked bucket.
pub(super) fn state_of(resyncer: &ReplicationResyncer, bucket: &str, arn: &str) -> TargetReplicationResyncStatus {
    let tracked = resyncer.status_map.lock();
    tracked.get(bucket).expect("the bucket is tracked").targets_map[arn].clone()
}

/// The replication config of a bucket with one rule for `arn` of the given status.
pub(super) fn config_for(arn: &str, status: &str) -> replication::Config {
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
