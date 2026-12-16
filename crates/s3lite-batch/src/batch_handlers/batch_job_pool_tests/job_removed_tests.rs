use super::*;

// --- the reports of finished jobs ---

#[tokio::test]
async fn the_report_of_a_job_that_finished_long_ago_is_removed_with_the_job() {
    let (pool, store) = pool(4);
    let report = expire_report("job-1");
    write(&store, &report, &expire_report_bytes("job-1", Timestamp::from_secs_nanos(1_000_000_000, 0)));
    write(&store, &manifest("job-1"), &manifest_bytes("job-1"));
    list(&store, &[&report]);

    pool.cleanup_reports_once().await;

    assert_eq!(removed_objects(&store), vec![manifest("job-1").as_str(), report.as_str()].to_vec(), "the job goes before its report, so a finished job is never resumed without its outcome");
    let documents = store.documents.lock().unwrap();
    assert!(!documents.contains_key(&manifest("job-1")) && !documents.contains_key(&report), "both are gone from the store");
    assert_eq!(walked_prefixes(&store), vec![BATCH_JOB_REPORTS_PREFIX.to_string()], "the cleanup walks the reports, never the manifests");
}

#[tokio::test]
async fn a_failed_job_older_than_the_keep_is_removed_as_well() {
    let (pool, store) = pool(4);
    let report = expire_report("job-1");
    let record = BatchJobInfo {
        job_id: "job-1".to_string(),
        job_type: admin_types::BATCH_JOB_EXPIRE.to_string(),
        version: BATCH_EXPIRE_VERSION_V1 as i64,
        failed: true,
        last_update: Timestamp::from_secs_nanos(1_000_000_000, 0),
        ..Default::default()
    };
    let mut data = BATCH_EXPIRE_FORMAT.to_le_bytes().to_vec();
    data.extend_from_slice(&BATCH_EXPIRE_VERSION_V1.to_le_bytes());
    data.extend_from_slice(&record.encode_msg(Vec::new()));
    write(&store, &report, &data);
    list(&store, &[&report]);

    pool.cleanup_reports_once().await;

    assert_eq!(removed_objects(&store), vec![manifest("job-1").as_str(), report.as_str()].to_vec(), "a job that failed is as finished as one that completed, and its manifest is still removed first");
}

#[tokio::test]
async fn a_report_that_is_still_recent_is_left_alone() {
    let (pool, store) = pool(4);
    let report = expire_report("job-1");
    write(&store, &report, &expire_report_bytes("job-1", Timestamp::now()));
    list(&store, &[&report]);

    pool.cleanup_reports_once().await;

    assert!(removed_objects(&store).is_empty(), "the keep of three days has not passed");
    assert!(store.documents.lock().unwrap().contains_key(&report), "the report is still there to be described");
}

#[tokio::test]
async fn a_report_of_a_job_that_has_not_ended_is_never_removed() {
    let (pool, store) = pool(4);
    let report = expire_report("job-1");
    let record = BatchJobInfo {
        job_id: "job-1".to_string(),
        job_type: admin_types::BATCH_JOB_EXPIRE.to_string(),
        version: BATCH_EXPIRE_VERSION_V1 as i64,
        last_update: Timestamp::from_secs_nanos(1_000_000_000, 0),
        ..Default::default()
    };
    let mut data = BATCH_EXPIRE_FORMAT.to_le_bytes().to_vec();
    data.extend_from_slice(&BATCH_EXPIRE_VERSION_V1.to_le_bytes());
    data.extend_from_slice(&record.encode_msg(Vec::new()));
    write(&store, &report, &data);
    write(&store, &manifest("job-1"), &manifest_bytes("job-1"));
    list(&store, &[&report]);

    pool.cleanup_reports_once().await;

    assert!(removed_objects(&store).is_empty(), "a job that can still be resumed keeps both of its records");
}

#[tokio::test]
async fn a_report_that_names_no_job_is_removed_on_its_own() {
    let (pool, store) = pool(4);
    let report = expire_report("job-1");
    let record = BatchJobInfo {
        job_type: admin_types::BATCH_JOB_EXPIRE.to_string(),
        version: BATCH_EXPIRE_VERSION_V1 as i64,
        complete: true,
        last_update: Timestamp::from_secs_nanos(1_000_000_000, 0),
        ..Default::default()
    };
    let mut data = BATCH_EXPIRE_FORMAT.to_le_bytes().to_vec();
    data.extend_from_slice(&BATCH_EXPIRE_VERSION_V1.to_le_bytes());
    data.extend_from_slice(&record.encode_msg(Vec::new()));
    write(&store, &report, &data);
    list(&store, &[&report]);

    pool.cleanup_reports_once().await;

    assert_eq!(removed_objects(&store), vec![report.clone()], "there was no manifest to remove first, so only the report goes");
}

#[tokio::test]
async fn a_report_that_cannot_be_read_leaves_the_store_alone() {
    let (pool, store) = pool(4);
    let missing = expire_report("job-1");
    let unreadable = expire_report("job-2");
    store.bad_reads.lock().unwrap().insert(unreadable.clone());
    list(&store, &[&missing, &unreadable]);

    pool.cleanup_reports_once().await;

    assert!(removed_objects(&store).is_empty(), "a report the pool cannot read is not a finished job it may delete");
}

#[tokio::test]
async fn a_finished_job_whose_manifest_cannot_be_removed_keeps_its_report() {
    let (pool, store) = pool(4);
    let report = expire_report("job-1");
    write(&store, &report, &expire_report_bytes("job-1", Timestamp::from_secs_nanos(1_000_000_000, 0)));
    write(&store, &manifest("job-1"), &manifest_bytes("job-1"));
    *store.delete_error.lock().unwrap() = Some(|| anyhow::anyhow!("the meta volume is not writable"));
    list(&store, &[&report]);

    pool.cleanup_reports_once().await;

    assert!(store.documents.lock().unwrap().contains_key(&report), "the report outlives the job it belongs to, so a resumed job still sees its outcome");
    assert_eq!(removed_objects(&store), vec![manifest("job-1")], "the pool tried the job first and stopped there");
}

#[tokio::test]
async fn a_report_walk_that_fails_cleans_nothing_and_a_broken_key_does_not_stop_the_rest() {
    let (broken, store) = pool(4);
    *store.walk_error.lock().unwrap() = true;
    broken.cleanup_reports_once().await;
    assert_eq!(walked_prefixes(&store), vec![BATCH_JOB_REPORTS_PREFIX.to_string()], "the walk was still asked for the reports");
    assert!(removed_objects(&store).is_empty(), "nothing could be read, so nothing was removed");

    let (pool, store) = pool(4);
    let report = expire_report("job-1");
    write(&store, &report, &expire_report_bytes("job-1", Timestamp::from_secs_nanos(1_000_000_000, 0)));
    list(&store, &[&report]);
    *store.walk_item_error.lock().unwrap() = true;

    pool.cleanup_reports_once().await;

    assert_eq!(removed_objects(&store), vec![manifest("job-1").as_str(), report.as_str()].to_vec(), "the broken key was skipped and the readable report was still cleaned");
}

#[tokio::test]
async fn the_cleanup_waits_between_rounds_and_ends_with_the_pool() {
    let (pool, store) = pool(4);
    let waits = Arc::new(AtomicU32::new(0));
    let counted = waits.clone();
    let cleaning = {
        let pool = pool.clone();
        tokio::spawn(async move {
            pool.cleanup_reports(&move || {
                counted.fetch_add(1, Ordering::SeqCst);
                Duration::from_millis(5)
            })
            .await;
        })
    };
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(waits.load(Ordering::SeqCst) >= 2, "the cleanup drew a new wait after every round: {}", waits.load(Ordering::SeqCst));

    pool.ctx.cancel();
    cleaning.await.expect("the cleanup ends when the pool goes away");
    assert!(walked_prefixes(&store).iter().all(|prefix| prefix == BATCH_JOB_REPORTS_PREFIX), "every round walked the reports of finished jobs");
}

// --- what the startup discovery admits ---

#[tokio::test]
async fn a_pool_with_nothing_stored_finishes_its_discovery_at_once() {
    let (pool, store) = pool(4);

    pool.resume(&|| Duration::ZERO).await;

    assert_eq!(walked_prefixes(&store), vec![BATCH_JOB_PREFIX.to_string()], "the discovery walks the stored manifests once");
    let state = pool.jmu.lock();
    assert!(state.discovery_done, "with nothing stored there is no manifest left to admit");
    assert!(state.job_owners.is_empty(), "and it owns no job");
}

#[tokio::test]
async fn a_pool_that_is_going_away_finishes_its_discovery_without_a_walk() {
    let (pool, store) = pool(4);
    pool.ctx.cancel();

    pool.resume_with(&|| Duration::from_secs(3600), &|_| Duration::from_secs(3600)).await;

    assert!(walked_prefixes(&store).is_empty(), "a shutting-down pool never starts a scan");
    assert!(pool.jmu.lock().discovery_done, "and it still reports the discovery as finished");
}

#[tokio::test]
async fn an_uncertain_discovery_is_scanned_again_until_the_pool_ends() {
    let (pool, store) = pool(4);
    *store.walk_error.lock().unwrap() = true;
    let retries = Arc::new(AtomicU32::new(0));
    let counted = retries.clone();
    let shutting = pool.clone();

    pool.resume_with(&|| Duration::ZERO, &move |_retries| {
        let spent = counted.fetch_add(1, Ordering::SeqCst);
        if spent >= 1 {
            shutting.ctx.cancel();
            return Duration::from_secs(3600);
        }
        Duration::ZERO
    })
    .await;

    assert_eq!(walked_prefixes(&store), vec![BATCH_JOB_PREFIX.to_string(); 2], "the uncertain scan was tried once more before the pool ended");
    assert!(pool.jmu.lock().discovery_done, "a discovery cut short by shutdown is still closed");
}
