use super::*;

#[tokio::test]
async fn a_run_that_was_refused_schedules_nothing_more_from_its_walk() {
    let h = harness(allowed(), BatchJobRetry::default());
    let listed = sealed_version(&h, &crypto::S3, "").await;
    let Run { run, store, info } = start(&h, vec![listed], "").await;
    run.refuse(anyhow!("the credential that submitted the batch job has changed since submission; submit it again"));

    run.clone().execute().await.expect("the refusal already settled the run");

    assert!(store.infos_read.lock().unwrap().is_empty(), "the keys of a refused run are left to a later run");
    assert!(info.read().refused());
}

#[tokio::test]
async fn an_outage_pauses_the_job_instead_of_refusing_it() {
    let h = harness(allowed(), BatchJobRetry::default());
    let Run { run, info, .. } = start(&h, Vec::new(), "").await;

    run.refuse(batch_unavailable("IAM is not initialized", Some(anyhow!("the store is not ready"))).expect("an unavailable dependency"));

    assert!(!info.read().refused(), "an outage is not a decision about the job");
    assert_eq!(info.read().paused_reason, "IAM is not initialized: the store is not ready");
    assert!(run.ctx.is_cancelled(), "the workers of a run that stopped for an outage stop at once");
}

#[tokio::test]
async fn a_failure_after_the_run_has_been_told_to_stop_is_left_to_a_later_run() {
    let h = harness(allowed(), BatchJobRetry::default());
    let Run { run, .. } = start(&h, Vec::new(), "").await;
    run.ctx.cancel_with_cause(Some(anyhow!("a drive went down")));

    let attempt = run.after_failure(anyhow!("the copy of the version failed"));

    assert!(matches!(attempt, RotateAttempt::Abandoned), "a key that was not rotated is tried again by a later run");
}

#[tokio::test]
async fn a_version_left_in_place_by_object_lock_is_not_a_failure() {
    let h = harness(allowed(), BatchJobRetry::default());
    let Run { run, .. } = start(&h, Vec::new(), "").await;

    let attempt = run.after_failure(ObjectLocked { bucket: "photos".to_string(), object: "pics/a.jpg".to_string(), ..Default::default() }.into());

    assert!(matches!(attempt, RotateAttempt::Locked), "a protected version is skipped, not retried");
    assert!(!run.ctx.is_cancelled(), "and the run goes on with the next key");
}

#[tokio::test]
async fn a_worker_waits_for_the_gap_the_config_asks_for_between_versions() {
    let h = harness(allowed(), BatchJobRetry::default());
    let Run { run, .. } = start(&h, Vec::new(), "").await;
    run.app.batch.batch_config.write().key_rotation_workers_wait = Duration::from_millis(20);
    let object = ObjectInfo { name: "pics/a.jpg".to_string(), ..Default::default() };

    let started = Instant::now();
    let sequence = run.progress.begin();
    run.record_done(&object, sequence, BatchCounts { objects: 1, ..Default::default() }).await;

    assert!(started.elapsed() >= Duration::from_millis(20), "the next version waits for the gap the config asks for");
    run.progress.finish();
    assert_eq!(run.info.read().object, "pics/a.jpg", "the cursor of the job moved to the key it finished");
    assert_eq!(run.info.read().objects, 1, "and the key was counted when the walk ended");
}

#[tokio::test]
async fn a_state_that_cannot_be_saved_is_logged_and_does_not_end_the_run() {
    let h = harness(allowed(), BatchJobRetry::default());
    let Run { run, store, info } = start(&h, Vec::new(), "").await;
    let path = info.read().get_job_report_path().expect("a key rotation job writes a rotation report");
    store.bad_writes.lock().unwrap().insert(path.clone());
    let object = ObjectInfo { name: "pics/a.jpg".to_string(), ..Default::default() };

    let sequence = run.progress.begin();
    run.record_done(&object, sequence, BatchCounts { objects: 1, ..Default::default() }).await;
    run.persist().await;

    assert!(!run.ctx.is_cancelled(), "a report that cannot be written is logged, it does not stop the run");
    assert!(!store.documents.lock().unwrap().contains_key(&path), "nothing reached the meta volume");
    run.progress.finish();
    assert_eq!(info.read().object, "pics/a.jpg", "the run still counted the key it worked on");
}

#[tokio::test]
async fn a_run_that_cannot_report_to_its_endpoint_still_ends() {
    let mut h = harness(allowed(), BatchJobRetry::default());
    h.job.key_rotate.as_mut().expect("a key rotation job").flags.notify = BatchJobNotification { endpoint: "not a url".to_string(), ..Default::default() };
    let Run { run, info, .. } = start(&h, Vec::new(), "").await;

    run.clone().execute().await.expect("a notification that cannot be sent is logged, not returned");

    assert!(info.read().complete, "the job itself ended; only its notification did not");
}

#[tokio::test]
async fn a_version_the_store_cannot_read_is_a_failure_of_its_key() {
    let h = harness(allowed(), BatchJobRetry { attempts: 1, delay: 1_000, ..Default::default() });
    let listed = sealed_version(&h, &crypto::S3, "").await;
    h.store.bad_infos.lock().unwrap().insert("pics/a.jpg".to_string());
    let Run { run, store, info } = start(&h, vec![listed], "").await;

    run.clone().execute().await.expect("a version that cannot be read does not end the run");

    assert_eq!(info.read().objects_failed, 1, "the key is counted as failed once its tries are used up");
    assert!(store.copies.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_walk_of_a_run_hands_its_workers_only_the_versions_its_filter_selects() {
    let mut h = harness(allowed(), BatchJobRetry::default());
    h.job.key_rotate.as_mut().expect("a key rotation job").flags.filter.tags = vec![BatchJobKV { key: "env".to_string(), value: "prod".to_string(), ..Default::default() }];
    let listed = sealed_version(&h, &crypto::S3, "").await;
    let Run { run, store, info } = start(&h, vec![listed], "").await;
    *store.walk_applies_filter.lock().unwrap() = true;

    run.clone().execute().await.expect("a run whose filter matches nothing still walks its bucket");

    assert_eq!(*store.walks.lock().unwrap(), vec![("photos".to_string(), "pics/".to_string())], "the walk is asked for the prefix of the job");
    assert!(store.copies.lock().unwrap().is_empty(), "a version the filter of the job does not select is never rotated");
    assert!(info.read().complete && !info.read().failed, "a run that selected nothing finishes its walk all the same");
}

