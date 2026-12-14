use super::*;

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
