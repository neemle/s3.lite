use super::*;

#[tokio::test]
async fn an_outage_pauses_the_job_and_saves_it_without_calling_it_a_failure() {
    let Run { run, store, info, .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[], vec![version("a.jpg", true, false)], "").await;

    run.refuse(batch_unavailable("IAM is not initialized", Some(anyhow!("the store is not ready"))).expect("an unavailable dependency"));
    assert!(!info.read().refused(), "an outage is not a decision about the job");
    assert_eq!(info.read().paused_reason, "IAM is not initialized: the store is not ready");
    assert!(run.ensure_running().is_err(), "the workers of a run that stopped for an outage stop at once");

    let error = run.settle(WalkEnd::default()).await.expect_err("a run that stopped for an outage hands the outage back");
    assert!(is_batch_job_unavailable(&error), "the outage keeps its kind for whoever starts the job again: {error}");
    assert!(!info.read().failed && !info.read().complete, "a paused job is neither done nor failed");
    let path = info.read().get_job_report_path().expect("an expire job writes an expire report");
    assert!(store.documents.lock().unwrap().contains_key(&path), "the paused state of the job was saved in the meta volume");
}

#[tokio::test]
async fn a_version_a_rule_matches_is_deleted_by_its_version_id() {
    let Run { run, store, info } = run_answering(&[]).await;
    let mut counts = BatchCounts::default();

    run.expire_entries(&[entry("a.jpg", "v-1", false)], &mut counts).await.expect("the version is expired");

    assert_eq!(*store.version_deletes.lock().unwrap(), vec![("photos".to_string(), "a.jpg".to_string(), "v-1".to_string(), false)], "the run deletes the version the walk matched, not the key");
    assert_eq!((counts.objects, counts.objects_failed, counts.delete_markers_failed, counts.versions_skipped, counts.keys_refused), (0, 0, 0, 0, 0), "an expired version is neither a failure nor a skip");
    assert_eq!(info.read().objects, 1, "a removed version is counted at once, not at the cursor of the walk");
    assert_eq!(info.read().delete_markers, 0, "a version is not a delete marker");
}

#[tokio::test]
async fn a_version_object_lock_protects_is_left_in_place_and_not_retried() {
    let Run { run, store, info } = run_answering(&["locked"]).await;
    let mut counts = BatchCounts::default();

    run.expire_versions(&entry("a.jpg", "v-1", false), &mut counts).await.expect("a protected version is settled without an error");

    assert_eq!(store.version_deletes.lock().unwrap().len(), 1, "a version Object Lock protects is asked for once");
    assert_eq!(counts.versions_skipped, 1, "a protected version is a skip, not a failure");
    assert_eq!((counts.objects_failed, counts.delete_markers_failed, counts.keys_refused), (0, 0, 0), "a skip is not counted anywhere else");
    assert_eq!((info.read().objects, info.read().objects_failed, info.read().versions_skipped_locked), (0, 0, 0), "the skip is counted at the cursor, so a resumed run does not count it twice");
}

#[tokio::test]
async fn a_version_another_request_removed_is_not_counted_twice() {
    let Run { run, store, info } = run_answering(&["version gone"]).await;
    let mut counts = BatchCounts::default();

    run.expire_versions(&entry("a.jpg", "v-1", false), &mut counts).await.expect("a version that is gone needs no further attempt");

    assert_eq!(store.version_deletes.lock().unwrap().len(), 1, "a version that is gone is not asked for again");
    assert_eq!((counts.objects_failed, counts.versions_skipped, counts.keys_refused), (0, 0, 0), "a version removed concurrently is not a failure");
    assert_eq!((info.read().objects, info.read().delete_markers), (0, 0), "the run did not remove it, so it counts nothing");
}

#[tokio::test]
async fn a_version_of_a_key_that_was_deleted_is_expired_as_well() {
    let Run { run, store, info } = run_answering(&["object gone"]).await;
    let mut counts = BatchCounts::default();

    run.expire_versions(&entry("a.jpg", "v-1", false), &mut counts).await.expect("a key that is gone leaves nothing to expire");

    assert_eq!(store.version_deletes.lock().unwrap().len(), 1, "the run does not try the key again");
    assert_eq!((counts.objects_failed, counts.versions_skipped, counts.keys_refused), (0, 0, 0), "a key that is gone is not a failure");
    assert_eq!((info.read().objects, info.read().objects_failed), (0, 0));
}

#[tokio::test]
async fn a_store_that_refuses_a_delete_is_tried_again_and_the_version_counted_as_failed() {
    let Run { run, store, info } = authorized_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 1)], &[], vec![version("a.jpg", true, false)], "", retries(2)).await;
    *store.delete_answers.lock().unwrap() = vec!["refused".to_string()].into();
    let mut counts = BatchCounts::default();

    run.expire_versions(&entry("a.jpg", "v-1", false), &mut counts).await.expect("a version that cannot be expired is a count, not an error");

    assert_eq!(store.version_deletes.lock().unwrap().len(), 2, "the run tries the delete as many times as the job asks");
    assert_eq!((counts.objects_failed, counts.delete_markers_failed), (1, 0), "the version left in place is one failed object");
    assert_eq!((info.read().objects, info.read().objects_failed), (0, 0), "a failure is counted at the cursor, so a resumed run does not count it twice");
}

#[tokio::test]
async fn a_delete_marker_that_cannot_be_expired_counts_as_a_failed_marker() {
    let Run { run, store, .. } = authorized_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 1)], &[], vec![version("a.jpg", true, false)], "", retries(2)).await;
    *store.delete_answers.lock().unwrap() = vec!["refused".to_string()].into();
    let mut marker = entry("a.jpg", "v-1", false);
    marker.delete_marker = true;
    let mut counts = BatchCounts::default();

    run.expire_versions(&marker, &mut counts).await.expect("a marker that cannot be expired is a count, not an error");

    assert_eq!((counts.objects_failed, counts.delete_markers_failed), (0, 1), "a marker left in place is one failed marker");
    assert_eq!(store.version_deletes.lock().unwrap().len(), 2, "a marker is retried like any other version");
}

#[tokio::test]
async fn an_outage_behind_a_delete_ends_the_job_instead_of_counting_a_failure() {
    let Run { run, store, info } = run_answering(&["outage"]).await;
    let mut counts = BatchCounts::default();

    let error = run.expire_entries(&[entry("a.jpg", "v-1", false)], &mut counts).await.expect_err("an outage stops the run");

    assert!(is_batch_job_stopped(&error), "the run hands the outage back to whoever started the job: {error}");
    assert_eq!(store.version_deletes.lock().unwrap().len(), 1, "an outage is not retried version by version");
    assert_eq!((counts.objects_failed, counts.versions_skipped, counts.keys_refused), (0, 0, 0), "an outage counts nothing: a later run sees the version again");
    assert!(info.read().paused_reason.is_empty(), "the worker that found the outage does not pause the job; its batch does");
}

#[tokio::test]
async fn a_run_that_stopped_expires_no_more_versions() {
    let Run { run, store, .. } = run_answering(&[]).await;
    run.ctx.cancel_with_cause(Some(anyhow!("a drive went down")));
    let mut counts = BatchCounts::default();

    let error = run.expire_versions(&entry("a.jpg", "v-1", false), &mut counts).await.expect_err("a cancelled run stops at once");

    assert_eq!(error.to_string(), "context canceled", "the run says only that its context ended");
    assert!(store.version_deletes.lock().unwrap().is_empty(), "a cancelled run deletes nothing");
    assert_eq!((counts.objects_failed, counts.versions_skipped), (0, 0));
}

#[tokio::test]
async fn a_done_batch_moves_the_cursor_to_its_last_key() {
    let Run { run, store, info } = run_answering(&[]).await;
    let progress = Arc::new(new_batch_progress(run.info.clone(), "photos".to_string()));
    let sequence = progress.begin();
    run.workers.take().await;

    run.clone().expire_batch(vec![entry("a.jpg", "v-1", false), entry("b.jpg", "v-2", false)], progress.clone(), sequence).await;
    progress.finish();

    assert_eq!(store.version_deletes.lock().unwrap().len(), 2, "both versions of the batch were expired");
    assert_eq!(info.read().object, "b.jpg", "the cursor moves to the last key of the batch");
    assert_eq!((info.read().objects, info.read().objects_failed, info.read().versions_skipped_locked), (2, 0, 0), "the versions the batch removed are counted once");
}

#[tokio::test]
async fn a_batch_of_a_run_that_stopped_for_another_reason_is_left_to_a_later_run() {
    let Run { run, store, info } = run_answering(&[]).await;
    run.ctx.cancel_with_cause(Some(anyhow!("a drive went down")));
    let progress = Arc::new(new_batch_progress(run.info.clone(), "photos".to_string()));
    let sequence = progress.begin();
    run.workers.take().await;

    run.clone().expire_batch(vec![entry("a.jpg", "v-1", false)], progress.clone(), sequence).await;
    progress.finish();

    assert!(store.version_deletes.lock().unwrap().is_empty(), "a batch of a run that stopped expires nothing");
    assert_eq!(info.read().object, "", "the cursor does not move past a batch that was not done");
    assert!(!info.read().refused() && !info.read().failed, "a run that stopped for its own reason is not refused by its batch");
    assert!(info.read().paused_reason.is_empty(), "nor is it paused: only an outage pauses a job");
}

#[tokio::test]
async fn the_workers_of_a_run_stop_at_a_cancelled_context() {
    let Run { run, store, info } = run_answering(&[]).await;
    let (batches_tx, batches_rx) = mpsc::channel(4);
    batches_tx.send(vec![entry("a.jpg", "v-1", false)]).await.expect("a batch is handed to the workers");
    run.ctx.cancel_with_cause(Some(anyhow!("a drive went down")));

    run.clone().expire_batches(batches_rx).await;

    assert!(store.version_deletes.lock().unwrap().is_empty(), "a cancelled run does not even start the batch it was handed");
    assert_eq!(info.read().object, "", "the cursor of a run that stopped did not move");
}

#[tokio::test]
async fn a_rule_that_retains_nothing_purges_the_whole_key_once() {
    let Run { run, store, info } = run_answering(&[]).await;
    *store.purge_removed.lock().unwrap() = vec![(5usize, 2usize)].into();
    let mut counts = BatchCounts::default();

    run.expire_all_versions(&entry("a.jpg", "v-1", true), &mut counts).await.expect("the key is purged");

    assert_eq!(*store.version_deletes.lock().unwrap(), vec![("photos".to_string(), "a.jpg".to_string(), String::new(), true)], "the purge names the key, not one version of it");
    assert_eq!((info.read().objects, info.read().delete_markers), (3, 2), "what the purge removed is counted at once, markers apart");
    assert_eq!((counts.keys_refused, counts.objects_failed, counts.delete_markers_failed), (0, 0, 0), "a purge that removed everything is not a failure");
}

#[tokio::test]
async fn a_key_with_a_transitioned_version_is_refused_and_not_retried() {
    let Run { run, store, info } = run_answering(&["transitioned"]).await;
    let mut counts = BatchCounts::default();

    run.expire_all_versions(&entry("a.jpg", "v-1", true), &mut counts).await.expect("a key the purge refuses is settled without an error");

    assert_eq!(store.version_deletes.lock().unwrap().len(), 1, "a key the purge refuses is asked for once");
    assert_eq!(counts.keys_refused, 1, "the refused key is counted as refused");
    assert_eq!((counts.objects_failed, counts.delete_markers_failed, counts.versions_skipped), (0, 0, 0), "a refusal is not a failure and not a skip");
    assert_eq!((info.read().objects, info.read().keys_refused), (0, 0), "the refusal is counted at the cursor of the walk");
}

#[tokio::test]
async fn a_key_whose_latest_version_changed_since_the_walk_is_left_alone() {
    let Run { run, store, .. } = run_answering(&["changed"]).await;
    let mut counts = BatchCounts::default();

    run.expire_all_versions(&entry("a.jpg", "v-1", true), &mut counts).await.expect("a key that changed is not expired");

    assert_eq!(store.version_deletes.lock().unwrap().len(), 1, "the purge is asked for once and finds the key changed");
    assert_eq!((counts.keys_refused, counts.objects_failed, counts.delete_markers_failed, counts.versions_skipped), (0, 0, 0, 0), "a key that changed is neither refused nor failed");
}

#[tokio::test]
async fn a_purge_that_stopped_at_its_budget_continues_without_spending_an_attempt() {
    let Run { run, store, info } = authorized_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[], vec![version("a.jpg", true, false)], "", retries(1)).await;
    *store.delete_answers.lock().unwrap() = vec!["budget".to_string(), String::new()].into();
    *store.purge_removed.lock().unwrap() = vec![(3usize, 0usize), (2usize, 0usize)].into();
    let mut counts = BatchCounts::default();

    run.expire_all_versions(&entry("a.jpg", "v-1", true), &mut counts).await.expect("the next purge removes the rest of the key");

    assert_eq!(store.version_deletes.lock().unwrap().len(), 2, "the purge went on after its budget without spending a retry attempt");
    assert_eq!((info.read().objects, info.read().delete_markers), (5, 0), "both purges counted what they removed");
    assert_eq!((counts.objects_failed, counts.keys_refused), (0, 0), "a key purged over two attempts is not a failure");
}
