use super::*;

#[tokio::test]
async fn a_run_takes_the_retry_of_its_job_and_the_cursor_of_an_earlier_run() {
    let h = harness(allowed(), BatchJobRetry { attempts: 2, delay: 5_000_000, ..Default::default() });
    let Run { run, .. } = start(&h, Vec::new(), "pics/b.jpg").await;

    assert_eq!(run.retry_attempts, 2, "the job says how often a version is tried");
    assert_eq!(run.delay_ns, 5_000_000, "and how long to wait between two tries");
    assert_eq!(run.resume_after, "pics/b.jpg", "the run starts after the key an earlier run finished");
}

#[tokio::test]
async fn a_job_that_asks_for_no_retry_takes_the_default_of_the_server() {
    let h = harness(allowed(), BatchJobRetry::default());
    let Run { run, .. } = start(&h, Vec::new(), "").await;

    assert_eq!(run.retry_attempts, BATCH_KEY_ROTATE_JOB_DEFAULT_RETRIES);
    assert_eq!(run.delay_ns, BATCH_KEY_ROTATE_JOB_DEFAULT_RETRY_DELAY);
    assert!(run.resume_after.is_empty(), "a job that never ran walks from the first key");
}

#[tokio::test]
async fn the_walk_of_a_run_covers_the_bucket_and_prefix_of_its_job() {
    let h = harness(allowed(), BatchJobRetry::default());
    let Run { run, store, info } = start(&h, Vec::new(), "").await;

    run.clone().execute().await.expect("a walk over an empty prefix ends without an error");

    assert_eq!(*store.walks.lock().unwrap(), vec![("photos".to_string(), "pics/".to_string())], "the walk is asked for the prefix of the job");
    assert!(info.read().complete && !info.read().failed, "a run that walked to the end of the bucket is done");
    let path = info.read().get_job_report_path().expect("a key rotation job writes a rotation report");
    assert!(store.documents.lock().unwrap().contains_key(&path), "the state of the job was saved in the meta volume");
}

#[tokio::test]
async fn a_walk_that_cannot_start_pauses_the_job_and_hands_the_outage_back() {
    let h = harness(allowed(), BatchJobRetry::default());
    let Run { run, store, info } = start(&h, Vec::new(), "").await;
    *store.walk_error.lock().unwrap() = true;

    let error = run.clone().execute().await.expect_err("a meta volume that is down stops the run");

    assert!(is_batch_job_unavailable(&error), "an outage keeps its kind for whoever starts the job again: {error}");
    assert_eq!(info.read().paused_reason, "object listing unavailable: the walk of the meta volume failed");
    assert!(!info.read().failed && !info.read().complete, "a paused job is neither done nor failed");
}

#[tokio::test]
async fn a_walk_of_a_bucket_that_is_not_there_ends_the_run_with_that_error() {
    let h = harness(allowed(), BatchJobRetry::default());
    let Run { run, store, info } = start(&h, Vec::new(), "").await;
    *store.walk_missing_bucket.lock().unwrap() = true;

    let error = run.clone().execute().await.expect_err("the bucket of the job is gone");

    assert!(is_err_bucket_not_found(&error), "a missing bucket is reported as it is, not as an outage: {error}");
    assert!(info.read().paused_reason.is_empty(), "a missing bucket does not pause the job");
}

#[tokio::test]
async fn a_listing_that_fails_midway_becomes_the_cause_of_the_run() {
    let h = harness(allowed(), BatchJobRetry::default());
    let Run { run, store, info } = start(&h, Vec::new(), "").await;
    *store.walk_item_error.lock().unwrap() = true;

    let error = run.clone().execute().await.expect_err("a walk that fails in the middle stops the run");

    assert!(is_batch_job_unavailable(&error), "the run stops for an outage: {error}");
    assert_eq!(info.read().paused_reason, "object listing unavailable: a drive is down", "the reason the walk gave is kept");
    assert!(!info.read().complete, "the keys after the failure are left to a later run");
}

#[tokio::test]
async fn a_run_that_stops_before_the_end_of_its_walk_leaves_the_rest_to_a_later_run() {
    let h = harness(allowed(), BatchJobRetry::default());
    let Run { run, store, info } = start(&h, Vec::new(), "").await;
    run.ctx.cancel_with_cause(Some(anyhow!("the worker ran out of memory")));

    let error = run.clone().execute().await.expect_err("a run that stopped early hands its cause back");

    assert_eq!(error.to_string(), "the worker ran out of memory");
    assert!(!info.read().complete && !info.read().failed, "a run that stopped early is neither done nor failed");
    let path = info.read().get_job_report_path().expect("a key rotation job writes a rotation report");
    assert!(store.documents.lock().unwrap().contains_key(&path), "what the run did reach was saved");
}

#[tokio::test]
async fn a_key_at_the_cursor_of_an_earlier_run_is_not_rotated_again() {
    let h = harness(allowed(), BatchJobRetry::default());
    let listed = sealed_version(&h, &crypto::S3, "").await;
    let Run { run, store, info } = start(&h, vec![listed], "pics/a.jpg").await;

    run.clone().execute().await.expect("the run ends");

    assert!(store.infos_read.lock().unwrap().is_empty(), "the key an earlier run finished is not even read");
    assert!(store.copies.lock().unwrap().is_empty(), "and nothing is written for it");
    assert_eq!(info.read().objects, 0);
}

#[tokio::test]
async fn a_version_that_is_not_encrypted_is_left_exactly_as_it_is() {
    let h = harness(allowed(), BatchJobRetry::default());
    let plain = ObjectInfo { name: "pics/plain.jpg".to_string(), version_id: "v-1".to_string(), ..Default::default() };
    let Run { run, store, info } = start(&h, vec![plain], "").await;

    run.clone().execute().await.expect("the run ends");

    assert!(store.infos_read.lock().unwrap().is_empty(), "a key with no key to rotate is never read");
    assert_eq!(info.read().objects, 0);
    assert!(info.read().complete, "a bucket with nothing to rotate is still a job that finished");
}

#[tokio::test]
async fn a_version_the_walk_lists_is_rotated_and_counted_done() {
    let h = harness(allowed(), BatchJobRetry::default());
    let listed = sealed_version(&h, &crypto::S3, "").await;
    let Run { run, store, info } = start(&h, vec![listed], "").await;

    run.clone().execute().await.expect("the run rotates the version the walk listed");

    assert_eq!(*store.infos_read.lock().unwrap(), vec!["pics/a.jpg?v-1".to_string()], "the version is read by the id the walk listed");
    let copies = store.copies.lock().unwrap();
    assert_eq!(copies.len(), 1, "the version is written back once, in place");
    assert!(crypto::S3.is_encrypted(&copies[0].1.user_defined), "and stays SSE-S3");
    drop(copies);
    assert_eq!(info.read().objects, 1, "the run counted the version it rotated");
    assert_eq!(info.read().object, "pics/a.jpg", "the cursor of the job moved to the key it finished");
    assert!(info.read().complete && !info.read().failed);
}

#[tokio::test]
async fn a_version_sealed_with_sse_kms_is_rotated_with_the_key_of_the_server() {
    let h = harness(allowed(), BatchJobRetry::default());
    let listed = sealed_version(&h, &crypto::S3KMS, "batch-key").await;
    let Run { run, store, info } = start(&h, vec![listed], "").await;

    run.clone().execute().await.expect("an SSE-KMS version is rotated too");

    let copies = store.copies.lock().unwrap();
    assert_eq!(copies.len(), 1, "a version sealed by key name is scheduled although it is not SSE-S3");
    assert!(crypto::S3KMS.is_encrypted(&copies[0].1.user_defined), "and stays SSE-KMS");
    drop(copies);
    assert_eq!(info.read().objects, 1);
}

#[tokio::test]
async fn a_version_under_a_legal_hold_is_skipped_and_never_retried() {
    let h = harness(allowed(), BatchJobRetry { attempts: 3, delay: 1_000, ..Default::default() });
    let listed = sealed_version(&h, &crypto::S3, "").await;
    {
        let mut versions = h.store.versions.lock().unwrap();
        let stored = versions.get_mut("pics/a.jpg").expect("the version is there");
        stored.user_defined.insert(xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_string(), "ON".to_string());
    }
    let Run { run, store, info } = start(&h, vec![listed], "").await;

    run.clone().execute().await.expect("a protected version does not end the run");

    assert_eq!(*store.infos_read.lock().unwrap(), vec!["pics/a.jpg?v-1".to_string()], "a protected version is tried once, not again");
    assert!(store.copies.lock().unwrap().is_empty(), "and never written");
    assert_eq!(info.read().versions_skipped_locked, 1, "the run counts the version it left in place");
    assert_eq!(info.read().objects_failed, 0, "Object Lock protecting a version is not a failure");
    assert!(info.read().complete);
}

#[tokio::test]
async fn a_version_the_submitter_may_not_touch_refuses_the_job() {
    let h = harness(TestBatchPolicies::default(), BatchJobRetry { attempts: 3, delay: 1_000, ..Default::default() });
    let listed = sealed_version(&h, &crypto::S3, "").await;
    let Run { run, store, info } = start(&h, vec![listed], "").await;

    run.clone().execute().await.expect("the refusal settles the run; it is not an error of the walk");

    assert!(info.read().refused(), "a submitter that cannot rotate ends the job for its owner");
    assert!(info.read().failure_reason.contains("not allowed s3:GetObject"), "the reason of the refusal is recorded: {}", info.read().failure_reason);
    assert!(store.copies.lock().unwrap().is_empty(), "nothing was written for a version the submitter may not touch");
    assert_eq!(info.read().objects, 0, "a refused key is not counted as done");
    assert!(!info.read().complete && info.read().failed, "a refused job did not finish");
}

#[tokio::test]
async fn a_version_that_fails_every_time_is_retried_and_then_counted_failed() {
    let h = harness(allowed(), BatchJobRetry { attempts: 2, delay: 1_000, ..Default::default() });
    let listed = sealed_version(&h, &crypto::S3, "").await;
    h.store.bad_copies.lock().unwrap().insert("pics/a.jpg".to_string());
    let Run { run, store, info } = start(&h, vec![listed], "").await;

    run.clone().execute().await.expect("a version that cannot be rotated does not end the run");

    assert_eq!(*store.infos_read.lock().unwrap(), vec!["pics/a.jpg?v-1".to_string(); 2], "the version was tried as many times as the job asked for");
    assert_eq!(info.read().objects_failed, 1, "the version that never worked is counted as failed");
    assert_eq!(info.read().object, "pics/a.jpg", "the key that failed is still a key the run passed");
    assert!(!info.read().complete && info.read().failed, "a run with a failed version is not complete");
}
