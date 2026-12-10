use super::*;

#[tokio::test]
pub(super) async fn a_retry_of_a_delete_marker_the_target_answers_is_removed_as_usual() {
    let h = push_run_over(Vec::new(), &[], Arc::new(TestBatchPolicies { mapped: Some(allow_push_reads()), ..Default::default() }), 2);
    h.far.answer("HEAD", "", Reply::ok());
    h.far.answer("DELETE", "", Reply::ok());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &marker("a.txt", "v9"), 2, &stop).await;

    assert_eq!(asked_of(&h.far, "HEAD").len(), 1, "the retry first asks the target what it holds of this version");
    let removed = asked_of(&h.far, "DELETE");
    assert_eq!(removed.len(), 1, "the target answered that it holds nothing, so the marker is removed: {removed:?}");
    assert_eq!(removed[0].uri, "https://target.example.com/archive/a.txt?versionId=v9", "the removal names the version: {}", removed[0].uri);

    let info = h.run.progress.snapshot();
    assert_eq!((info.delete_markers, info.delete_markers_failed), (1, 0), "the marker is removed on the retry");
}

#[tokio::test]
pub(super) async fn a_purged_key_pushed_to_an_s3_service_is_removed_without_a_version() {
    let h = push_run_def(Vec::new(), &[], Arc::new(TestBatchPolicies { mapped: Some(allow_push_reads()), ..Default::default() }), 1, s3_target_definition());
    h.far.answer("DELETE", "", Reply::ok());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &purged("old.txt"), 1, &stop).await;

    let removed = asked_of(&h.far, "DELETE");
    assert_eq!(removed.len(), 1, "an S3 target is asked to remove the purged key: {removed:?}");
    assert!(!removed[0].uri.contains("versionId="), "an S3 service is not told about a version of this cluster: {}", removed[0].uri);
    assert_eq!(header_of(&removed[0], "X-S3lite-Source-DeleteMarker"), "", "an S3 service is not asked to keep a marker of a version it never had");
    assert_eq!(header_of(&removed[0], "X-Amz-Replication-Status"), "REPLICA", "the removal is still marked as a replica");
}

#[tokio::test]
pub(super) async fn a_push_to_an_s3_service_sends_no_internal_replication_headers() {
    let h = push_run_def(vec![stored("a.txt", 5)], &[("a.txt", "hello")], Arc::new(TestBatchPolicies { mapped: Some(allow_push_reads()), ..Default::default() }), 1, s3_target_definition());
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a push to an S3 service is a plain copy");

    let puts = asked_of(&h.far, "PUT");
    assert_eq!(puts.len(), 1, "the version is put once: {puts:?}");
    assert_eq!(puts[0].uri, "https://target.example.com/archive/a.txt", "an S3 service is given the key, not a version of this cluster: {}", puts[0].uri);
    assert_eq!(puts[0].body, b"hello", "the bytes of the version are what is sent");
    for name in ["X-S3lite-Source-Mtime", "X-S3lite-Source-Etag", "X-S3lite-Source-Replication-Request"] {
        assert_eq!(header_of(&puts[0], name), "", "{name} is an s3.lite header: an S3 service would not understand it");
    }

    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (1, 0), "the copy to the S3 service is counted done");
    assert!(info.complete, "the job is done after one clean attempt");
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_multipart_version_of_the_source_is_uploaded_to_the_target_part_by_part() {
    let h = push_run(vec![stored("big.bin", 9)], &[("big.bin", "abcdefghi")]);
    h.store.opened.lock().unwrap().insert("big.bin".to_string(), stored_multipart("big.bin", "6f1e5a08-2f9e-4c1d-9b3a-7c2d1e0f4a55", &[(1, 3), (2, 6)]));
    h.far.only("POST", "uploads=", Reply::xml("<InitiateMultipartUploadResult><Bucket>archive</Bucket><Key>big.bin</Key><UploadId>up-7</UploadId></InitiateMultipartUploadResult>"));
    h.far.answer("PUT", "partNumber=", Reply::ok().with("ETag", "\"part-of-the-copy\""));
    h.far.answer("POST", "uploadId=", Reply::xml("<CompleteMultipartUploadResult><Location>https://target.example.com/archive</Location><Bucket>archive</Bucket><Key>big.bin</Key><ETag>\"0123456789abcdef0123456789abcdef-2\"</ETag></CompleteMultipartUploadResult>"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a multipart version is copied part by part");

    let posts = asked_of(&h.far, "POST");
    assert_eq!(posts.len(), 2, "the copy starts one upload and completes it: {posts:?}");
    assert!(posts[0].uri.contains("uploads="), "the upload is started at the target: {}", posts[0].uri);
    assert!(posts[1].uri.contains("uploadId=up-7"), "the upload is completed under the ID the target gave: {}", posts[1].uri);
    let parts = asked_of(&h.far, "PUT");
    assert_eq!(parts.len(), 2, "each part of the source is uploaded on its own: {parts:?}");
    assert_eq!(parts[0].body, b"abc", "the first part carries its own bytes");
    assert_eq!(parts[1].body, b"defghi", "the second part carries the rest of the version");

    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (1, 0), "the multipart version is counted once, not per part");
    assert!(info.complete, "the job is done after one clean attempt");
}

// ---------------------------------------------------------------------------
// How a run begins, and how it ends when the source or the listener is gone.
// ---------------------------------------------------------------------------

#[tokio::test]
pub(super) async fn a_delete_marker_pushed_to_an_s3_service_skips_the_versions_under_it() {
    let h = push_run_def(vec![marker("a.txt", "v2"), stored("a.txt", 5)], &[("a.txt", "hello")], Arc::new(TestBatchPolicies { mapped: Some(allow_push_reads()), ..Default::default() }), 1, s3_target_definition());
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("an attempt that asked nothing of the target still ends cleanly");

    assert!(h.far.requests().is_empty(), "an S3 service is not asked to remove a marker of this cluster, nor to take the versions under it");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed, info.delete_markers, info.delete_markers_failed), (0, 0, 0, 0), "nothing was copied, so nothing is counted");
    assert!(info.complete, "an attempt without a failed item completes the job");
}

#[tokio::test]
pub(super) async fn a_run_begins_with_the_progress_of_its_job_and_the_retries_of_its_flags() {
    let h = push_run_def(Vec::new(), &[], Arc::new(TestBatchPolicies { mapped: Some(allow_push_start()), ..Default::default() }), 1, push_definition());

    let started = begun(&h).await.expect("the submitter may start this job");
    assert!(started.is_some(), "the job has something left to run");
    let run = started.unwrap();

    assert!(matches!(run.direction, Direction::Push), "a job whose source is a bucket of this cluster pushes");
    assert_eq!(run.retry_attempts, BATCH_REPL_JOB_DEFAULT_RETRIES, "a job that names no retries gets the default number of attempts");
    assert_eq!(run.retry_delay, BATCH_REPL_JOB_DEFAULT_RETRY_DELAY, "and the default gap between them");
    assert_eq!(run.job.id, "job-7", "the run carries the job it was given");
    assert!(h.store.write_paths.lock().unwrap().iter().any(|path| path.contains("job-7")), "beginning a job saves the progress it starts from: {:?}", h.store.write_paths.lock().unwrap());
    assert!(h.far.requests().is_empty(), "beginning a job asks nothing of the remote end");
}

#[tokio::test]
pub(super) async fn a_run_begins_with_the_retries_its_job_asks_for() {
    let mut definition = push_definition();
    definition.flags.retry = BatchJobRetry { attempts: 2, delay: 2_000_000_000, ..Default::default() };
    let h = push_run_def(Vec::new(), &[], Arc::new(TestBatchPolicies { mapped: Some(allow_push_start()), ..Default::default() }), 1, definition);

    let started = begun(&h).await.expect("the submitter may start this job");
    assert!(started.is_some(), "the job has something left to run");
    let run = started.unwrap();

    assert_eq!(run.retry_attempts, 2, "the job says how many attempts it wants");
    assert_eq!(run.retry_delay, 2_000_000_000, "and how long to wait between them, in nanoseconds");
}

#[tokio::test]
pub(super) async fn a_job_whose_report_says_it_is_done_begins_as_nothing_to_run() {
    let h = push_run(vec![stored("a.txt", 5)], &[("a.txt", "hello")]);
    let ctx = Ctx::background();
    h.run.clone().run(&ctx).await.expect("a clean attempt completes the job");

    let again = push_run_def_store(Vec::new(), &[("a.txt", "hello")], Arc::new(TestBatchPolicies { mapped: Some(allow_push_start()), ..Default::default() }), 1, push_definition(), h.store.clone());
    let walked = again.store.walks.lock().unwrap().len();
    assert!(begun(&again).await.expect("the saved report of the job is readable").is_none(), "a job that is already complete has nothing left to run");
    assert_eq!(again.store.walks.lock().unwrap().len(), walked, "a finished job never walks its source again");
}

#[tokio::test]
pub(super) async fn a_job_whose_submitter_may_no_longer_list_its_source_never_begins() {
    let h = push_run_def(Vec::new(), &[], Arc::new(TestBatchPolicies::default()), 1, push_definition());

    assert!(begun(&h).await.expect("a refusal is an outcome of the job, not an outage").is_none(), "a submitter that may not list its bucket cannot start the job");

    let report = h.run.job.get_job_report_path().expect("a replicate job keeps a replicate report");
    let mut saved = BatchJobInfo::default();
    saved.load_by_path(&Ctx::background(), &*h.store, &report).await.expect("the refusal is saved under the report of the job");
    assert!(saved.refused(), "the report of the job says it was refused: {}", saved.failure_reason);
    assert!(h.store.walks.lock().unwrap().is_empty(), "a refused job never walks its source");
}

#[tokio::test]
pub(super) async fn a_report_that_cannot_be_read_keeps_the_job_from_beginning() {
    let h = push_run_def(Vec::new(), &[], Arc::new(TestBatchPolicies { mapped: Some(allow_push_start()), ..Default::default() }), 1, push_definition());
    let report = h.run.job.get_job_report_path().expect("a replicate job keeps a replicate report");
    h.store.bad_reads.lock().unwrap().insert(report.clone());

    let started = begun(&h).await;
    assert!(started.is_err(), "a progress record that cannot be read leaves the job to a later start");
    let error = started.err().unwrap();
    assert!(is_batch_job_unavailable(&error), "the run says the store was unavailable rather than deciding for the job: {error}");
    assert!(error.to_string().contains("loading job progress"), "the run says which read failed: {error}");
    assert!(h.store.walks.lock().unwrap().is_empty(), "a job that could not load its progress never walks its source");
}

#[tokio::test]
pub(super) async fn a_report_that_cannot_be_written_keeps_the_job_from_beginning() {
    let h = push_run_def(Vec::new(), &[], Arc::new(TestBatchPolicies { mapped: Some(allow_push_start()), ..Default::default() }), 1, push_definition());
    let report = h.run.job.get_job_report_path().expect("a replicate job keeps a replicate report");
    h.store.bad_writes.lock().unwrap().insert(report.clone());

    let started = begun(&h).await;
    assert!(started.is_err(), "a progress record that cannot be saved leaves the job to a later start");
    let error = started.err().unwrap();
    assert!(is_batch_job_unavailable(&error), "the run says the store was unavailable rather than starting blind: {error}");
    assert!(error.to_string().contains("saving job progress"), "the run says which write failed: {error}");
    assert!(h.far.requests().is_empty(), "a job that could not save its start never reaches the target");
}

#[tokio::test]
pub(super) async fn an_outage_of_the_policy_store_pauses_the_run_and_says_so() {
    let h = push_run_over(vec![stored("a.txt", 5)], &[("a.txt", "hello")], Arc::new(TestBatchPolicies { failure: Some("the policy store is not reachable".to_string()), ..Default::default() }), 1);
    let ctx = Ctx::background();

    let error = h.run.clone().run(&ctx).await.expect_err("an outage of the identity store is handed back to the pool");
    assert!(is_batch_job_unavailable(&error), "the run says the policy store was unavailable, which is not a decision about the job: {error}");
    assert!(h.far.requests().is_empty(), "a version that cannot be authorized never reaches the target");

    let info = h.run.progress.snapshot();
    assert!(!info.refused(), "an outage is not a refusal of the job: {}", info.failure_reason);
    assert!(info.paused_reason.contains("IAM policy lookup"), "the job says which lookup failed: {}", info.paused_reason);
}

#[tokio::test]
pub(super) async fn a_source_bucket_that_is_not_there_ends_the_run_with_that_error() {
    let h = push_run(Vec::new(), &[]);
    *h.store.walk_missing_bucket.lock().unwrap() = true;
    let ctx = Ctx::background();

    let error = h.run.clone().run(&ctx).await.expect_err("a source bucket that is gone is not something the pool can retry");
    assert!(!is_batch_job_unavailable(&error), "a missing bucket is a fact about the job, not an outage: {error}");
    assert!(error.to_string().contains("photos"), "the error names the bucket that is missing: {error}");
    assert_eq!(h.store.walks.lock().unwrap().len(), 1, "the run gives up after the first walk of a bucket that is not there");

    let info = h.run.progress.snapshot();
    assert!(!info.complete && !info.failed, "the job is left for whoever starts it again");
}

#[tokio::test]
pub(super) async fn a_notify_endpoint_that_does_not_answer_does_not_lose_the_run() {
    let mut definition = push_definition();
    definition.flags.notify = BatchJobNotification { endpoint: "https://target.example.com/notify".to_string(), token: "job-token".to_string(), ..Default::default() };
    let h = push_run_def(vec![stored("a.txt", 5)], &[("a.txt", "hello")], Arc::new(TestBatchPolicies { mapped: Some(allow_push_reads()), ..Default::default() }), 1, definition);
    h.far.answer("POST", "/notify", Reply::error(http::StatusCode::INTERNAL_SERVER_ERROR, "InternalError", "the listener of the job is not answering"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a job that cannot tell its listener is still a done job");

    let told = asked_of(&h.far, "POST");
    assert_eq!(told.len(), 1, "the run tells its listener once, at the end of the attempt: {told:?}");
    assert_eq!(told[0].uri, "https://target.example.com/notify", "the notification goes to the endpoint the job names");
    assert_eq!(told[0].authorization, "job-token", "the listener is given the token of the job");
    assert!(h.run.progress.read().complete, "the job is complete even though its listener is down");
}

// ---------------------------------------------------------------------------
// What a retry decides at the target, where a pull writes, and how a job is started.
// ---------------------------------------------------------------------------

#[tokio::test]
pub(super) async fn a_retry_of_a_version_the_target_already_holds_is_not_copied_again() {
    let h = push_run_over(Vec::new(), &[("a.txt", "hello")], Arc::new(TestBatchPolicies { mapped: Some(allow_push_start()), ..Default::default() }), 2);
    h.far.answer("HEAD", "", Reply::ok());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &stored("a.txt", 5), 2, &stop).await;

    assert!(asked_of(&h.far, "PUT").is_empty(), "the target holds the very version, so its bytes are sent again by nobody: {:?}", h.far.requests());
    let stats = asked_of(&h.far, "HEAD");
    assert_eq!(stats.len(), 1, "a retry asks the target once whether it holds the version: {:?}", h.far.requests());
    assert!(stats[0].uri.contains("/archive/a.txt"), "the question is about the key of the copy: {}", stats[0].uri);
    assert_eq!(header_of(&stats[0], "If-Match"), "\"0123456789abcdef0123456789abcdef\"", "the question names the ETag of the source version, so only an identical copy answers");

    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (1, 0), "the version the target already holds is counted done, not copied and not failed");
    assert_eq!((info.bucket.as_str(), info.object.as_str()), ("photos", "a.txt"), "the skipped version is the one the progress of the job names");
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_pulled_version_lands_under_the_prefix_the_target_names() {
    let mut definition = pull_definition();
    definition.target.prefix = "copied".to_string();
    let h = pull_run(definition);
    h.far.answer("GET", "versions=", versions_listing(&listed_version("a.txt", "v1", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a pull into a prefixed target completes the job");

    assert!(puts_of(&h.store, "a.txt").is_empty(), "the version is not written at the root of the target bucket: {:?}", h.store.write_paths.lock().unwrap());
    let puts = puts_of(&h.store, "copied/a.txt");
    assert_eq!(puts.len(), 1, "the key of the source is written under the prefix of the target: {:?}", h.store.write_paths.lock().unwrap());
    assert_eq!(puts[0].version_id, "v1", "the copy keeps the version ID of the source under its new name");
    assert_eq!(puts[0].preserve_e_tag, "0123456789abcdef0123456789abcdef", "and the ETag the source reported");

    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (1, 0), "the prefixed copy is counted done");
    assert!(info.complete, "the job is complete after one clean attempt");
}
