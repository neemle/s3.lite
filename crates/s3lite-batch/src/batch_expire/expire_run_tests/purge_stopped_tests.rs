use super::*;

#[tokio::test]
async fn a_purge_that_keeps_failing_counts_the_versions_it_left_in_place() {
    let Run { run, store, info } = authorized_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[], vec![version("a.jpg", true, false)], "", retries(2)).await;
    *store.delete_answers.lock().unwrap() = vec!["refused".to_string()].into();
    *store.purge_removed.lock().unwrap() = vec![(1usize, 0usize)].into();
    let mut counts = BatchCounts::default();

    run.expire_all_versions(&entry("a.jpg", "v-1", true), &mut counts).await.expect("a purge that cannot finish counts what it left");

    assert_eq!(store.version_deletes.lock().unwrap().len(), 2, "the purge is tried as many times as the job asks");
    assert_eq!(info.read().objects, 2, "each attempt counted the version it removed");
    assert_eq!((counts.objects_failed, counts.delete_markers_failed), (1, 0), "the version the walk saw and no purge removed is one failed object");
}

#[tokio::test]
async fn an_outage_behind_a_purge_ends_the_job_with_what_it_removed_counted() {
    let Run { run, store, info } = run_answering(&["outage"]).await;
    *store.purge_removed.lock().unwrap() = vec![(2usize, 1usize)].into();
    let mut counts = BatchCounts::default();

    let error = run.expire_all_versions(&entry("a.jpg", "v-1", true), &mut counts).await.expect_err("an outage stops the run");

    assert!(is_batch_job_stopped(&error), "the outage keeps its kind for whoever starts the job again: {error}");
    assert_eq!(store.version_deletes.lock().unwrap().len(), 1, "an outage is not retried key by key");
    assert_eq!((info.read().objects, info.read().delete_markers), (1, 1), "what the purge removed before the outage is still counted");
    assert_eq!((counts.objects_failed, counts.keys_refused), (0, 0), "the versions it left are left to a later run");
}

#[tokio::test]
async fn a_failed_purge_of_a_run_that_stopped_is_not_tried_again() {
    let Run { run, store, .. } = run_answering(&["refused"]).await;
    run.ctx.cancel_with_cause(Some(anyhow!("a drive went down")));
    let mut purged = PurgedCounts::default();
    let mut counts = BatchCounts::default();

    let error = run.try_purge(&entry("a.jpg", "v-1", true), 1, &mut purged, &mut counts).await.err().expect("a run that stopped spends no further attempt on a failed purge");

    assert_eq!(error.to_string(), "context canceled", "the run stops at its context, it does not retry: {error}");
    assert_eq!(store.version_deletes.lock().unwrap().len(), 1, "the purge that failed was the only one");
    assert_eq!((counts.keys_refused, counts.objects_failed), (0, 0), "the attempt that was not spent counts nothing");
}

#[tokio::test]
async fn a_batch_that_will_not_fit_is_not_handed_over_and_the_batcher_stops_reading() {
    // EXPIRE_BATCH_SIZE is 10: the eleventh pending version is sent only when the next key ends.
    let Run { run, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 1)], &[], Vec::new(), "").await;
    let listed = std::iter::once(version("a.jpg", true, false))
        .chain((0..=EXPIRE_BATCH_SIZE as u32).map(|_| version("a.jpg", false, false)))
        .chain(std::iter::once(version("b.jpg", true, false)))
        .collect::<Vec<_>>();

    let (results_tx, results_rx) = mpsc::channel(1);
    let (batches_tx, mut batches_rx) = mpsc::channel(1);
    batches_tx.try_send(Vec::new()).expect("the channel of the batches has one free slot to fill");

    let drive = async {
        for item in listed {
            results_tx.send(ItemOrErr { item, err: None }).await.expect("the batcher reads the listing");
        }
        // The batcher holds the last item once the one slot of the listing channel is free again, and it is holding its batch by then.
        while results_tx.capacity() == 0 {
            tokio::task::yield_now().await;
        }
        run.ctx.cancel();
    };
    let batched = async { ExpireBatcher::new(&run, batches_tx).collect(results_rx, &run.ctx.child()).await };
    let ((), walk_end) = tokio::join!(drive, batched);

    assert!(!walk_end.failed && walk_end.listing_error.is_none(), "the listing itself never failed: the run stopped while the batcher held a batch");
    let sentinel = batches_rx.recv().await.expect("the batch the test put into the one slot of the channel");
    assert!(sentinel.is_empty(), "the workers were handed nothing but what the test put in the channel first");
    assert!(batches_rx.try_recv().is_err(), "a batch the stopped run cannot take is not forced on a worker");
    assert!(!run.walk_done.load(Ordering::SeqCst), "a walk that stopped with its run does not report that it reached its end");
}

// --- how a run stops: the context it was started in, its saver, and a save that is too slow ---

#[tokio::test]
async fn a_run_whose_server_context_went_away_stops_without_a_walk() {
    let server = Ctx::background();
    let Run { run, store, info } = run_under(&server, vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &["a/", "b/"], vec![version("a/x.jpg", true, false)], "").await;

    server.cancel();
    let error = run.clone().execute().await.expect_err("a run cut short by the shutdown of its server hands the reason back");

    assert_eq!(error.to_string(), "context canceled", "the run hands back the end of its context: {error}");
    assert!(store.walks.lock().unwrap().is_empty(), "the walk of a run whose server went away never starts");
    assert!(!info.read().failed && !info.read().complete, "a run cut short by the shutdown of its server neither finished nor failed: a later run resumes it from the cursor");
    assert!(info.read().paused_reason.is_empty(), "a shutdown is neither an outage nor a missing bucket: the job is not put back in the queue");
    let path = info.read().get_job_report_path().expect("an expire job writes an expire report");
    assert!(store.documents.lock().unwrap().contains_key(&path), "the state of a run cut short was still saved");
}

#[tokio::test]
async fn a_listing_that_fails_after_the_run_stopped_adds_no_second_cause() {
    let Run { run, store, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &["a/"], Vec::new(), "").await;
    *store.walk_error.lock().unwrap() = true;
    let walk_ctx = run.ctx.child();
    walk_ctx.cancel_with_cause(Some(anyhow!("the run was stopped")));
    let (results_tx, _results_rx) = mpsc::channel(1);

    assert!(!run.walk_prefix(&walk_ctx, "a/", &results_tx).await, "the walk still says the listing failed");

    assert!(run.ctx.cause_err().is_none(), "the run keeps the cause it already had: it is not rewritten by a later failure");
}

#[tokio::test(start_paused = true)]
async fn the_saver_of_a_running_run_writes_when_its_timer_fires() {
    let Run { run, store, info } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[], Vec::new(), "").await;
    let path = info.read().get_job_report_path().expect("an expire job writes an expire report");
    let quit = CancellationToken::new();

    let saver = tokio::spawn(run.clone().save_periodically(quit.clone()));
    tokio::time::sleep(Duration::from_secs(11)).await;

    assert_eq!(store.write_paths.lock().unwrap().iter().filter(|written| *written == &path).count(), 1, "the timer of the saver wrote the state of the job once in ten seconds");

    quit.cancel();
    saver.await.expect("the saver ends with the run");
    assert_eq!(store.write_paths.lock().unwrap().iter().filter(|written| *written == &path).count(), 2, "the saver wrote the state once more as it stopped");
}

#[tokio::test]
async fn a_state_save_that_overruns_its_limit_is_dropped() {
    let job = expire_job(definition(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[]));
    let store = Arc::new(BatchObjects::default());
    *store.save_delay.lock().unwrap() = Duration::from_millis(200);
    let info = BatchJobInfoRef::new(BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), ..Default::default() });
    let ctx = Ctx::background();
    let mut run = ExpireRun::new(job.expire.as_ref().expect("an expire job"), ExpireLaunch { ctx: &ctx, api: store.clone(), job: &job, app: app(), info: info.clone() }).await.expect("a run of an expire job");
    run.persist_limit = Duration::from_millis(20);
    let path = info.read().get_job_report_path().expect("an expire job writes an expire report");

    run.persist(Duration::ZERO).await;

    assert!(!store.documents.lock().unwrap().contains_key(&path), "a state that does not fit its limit is not written behind the run");
    assert!(!run.ctx.is_cancelled(), "a save that was cut off does not end the run");
}

#[tokio::test]
async fn a_run_that_cannot_reach_its_notification_endpoint_still_ends() {
    let Run { run, store, info } = run_reporting_to("https://hooks.example.com/expire").await;
    let path = info.read().get_job_report_path().expect("an expire job writes an expire report");

    run.clone().settle(WalkEnd::default()).await.expect("a job that finished ends even when its endpoint cannot be reached");

    assert!(info.read().complete && !info.read().failed, "the walk reached its end, so the job is done");
    assert!(store.documents.lock().unwrap().contains_key(&path), "the state of the finished job was saved before the report was attempted");
}

#[tokio::test]
async fn a_worker_that_does_not_know_who_submitted_the_job_deletes_nothing() {
    let Run { run, store, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 1)], &[], vec![version("a.jpg", true, false)], "").await;
    let mut counts = BatchCounts::default();

    let error = run.expire_entries(&[entry("a.jpg", "v-1", false)], &mut counts).await.expect_err("a run cannot delete as a submitter it does not know");

    assert!(is_batch_job_stopped(&error), "an unknown submitter stops the job: {error}");
    assert!(store.version_deletes.lock().unwrap().is_empty(), "no version was deleted");
    assert_eq!((counts.objects, counts.objects_failed), (0, 0), "a version that was never attempted is counted nowhere");
    assert!(!is_batch_job_unavailable(&error), "a submitter the run cannot resolve is a denial, not an outage: its worker refuses the job instead of pausing it");
}

#[tokio::test]
async fn a_purge_of_a_run_that_stopped_is_not_started() {
    let Run { run, store, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[], vec![version("a.jpg", true, false)], "").await;
    let mut counts = BatchCounts::default();
    run.ctx.cancel_with_cause(Some(anyhow!("the server is shutting down")));

    let error = run.expire_all_versions(&entry("a.jpg", "v-1", true), &mut counts).await.expect_err("a stopped run does not start purging a key");

    assert_eq!(error.to_string(), "context canceled", "a stopped run ends the attempt at once, before any purge: {error}");
    assert!(store.deleted.lock().unwrap().is_empty(), "nothing was purged");
    assert_eq!(counts.keys_refused, 0, "a run that stopped refused no key");
}

