use super::*;

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_denied_listing_of_the_source_refuses_the_job() {
    let h = pull_run(pull_definition());
    h.far.only("GET", "versions=", Reply::error(http::StatusCode::FORBIDDEN, "AccessDenied", "the source will not list its bucket"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a refusal is the outcome of the run, not an error");

    let info = h.run.progress.snapshot();
    assert!(info.refused(), "the source refusing the listing refuses the job: {}", info.failure_reason);
    assert!(info.failure_reason.contains("source listing denied"), "the refusal says what was denied: {}", info.failure_reason);
    assert!(puts_of(&h.store, "a.txt").is_empty(), "a denied listing copies no version");
    assert!(h.store.write_paths.lock().unwrap().iter().any(|path| path.contains("job-9")), "the refusal of the job is saved with its report: {:?}", h.store.write_paths.lock().unwrap());
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn an_outage_of_the_source_listing_pauses_the_pull() {
    let h = pull_run(pull_definition());
    h.far.only("GET", "versions=", Reply::error(http::StatusCode::INTERNAL_SERVER_ERROR, "InternalError", "the source is down"));
    let ctx = Ctx::background();

    let error = h.run.clone().run(&ctx).await.expect_err("an outage is handed back to the pool that runs the job");
    assert!(is_batch_job_unavailable(&error), "the run says the listing was unavailable rather than calling it a decision: {error}");

    let info = h.run.progress.snapshot();
    assert!(!info.failed && !info.complete, "a paused pull is neither a failure nor a completion");
    assert!(info.paused_reason.contains("object listing unavailable"), "the job says why it stopped: {}", info.paused_reason);
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_source_of_the_s3_type_is_statted_before_it_is_copied() {
    let mut definition = pull_definition();
    definition.source.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    definition.flags.filter.metadata = vec![BatchJobKV { key: "x-amz-meta-team".to_string(), value: "core".to_string(), ..Default::default() }];
    let h = pull_run(definition);
    h.far.answer("GET", "list-type=2", plain_listing(&listed_plain("a.txt", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("HEAD", "/far-source/a.txt", stat_reply(&[("x-amz-meta-team", "core")]));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a pull from an S3 service completes");

    let statted = h.far.requests().into_iter().filter(|asked| asked.method == "HEAD").collect::<Vec<_>>();
    assert_eq!(statted.len(), 1, "a listing of an S3 service does not report user metadata, so the object is statted for the filter: {:?}", h.far.requests());
    assert_eq!(statted[0].uri, "https://source.example.com/far-source/a.txt", "the stat names the key the listing reported: {}", statted[0].uri);
    let puts = puts_of(&h.store, "a.txt");
    assert_eq!(puts.len(), 1, "the metadata matched the filter, so the object is copied");
    assert_eq!(puts[0].version_id, "", "an S3 service has no version IDs to keep, so the write names none");
    assert_eq!(h.run.progress.read().objects, 1, "the copied object is counted");
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_source_of_the_s3_type_has_its_tags_read_for_the_filter() {
    let mut definition = pull_definition();
    definition.source.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    definition.flags.filter.tags = vec![BatchJobKV { key: "env".to_string(), value: "prod".to_string(), ..Default::default() }];
    let h = pull_run(definition);
    h.far.answer("GET", "list-type=2", plain_listing(&listed_plain("a.txt", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("GET", "tagging=", Reply::xml("<Tagging><TagSet><Tag><Key>env</Key><Value>prod</Value></Tag></TagSet></Tagging>"));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a pull that reads the tags of its source completes");

    let tagged = h.far.requests().into_iter().filter(|asked| asked.uri.contains("tagging=")).collect::<Vec<_>>();
    assert_eq!(tagged.len(), 1, "the tags of the object are read for the tag filter: {:?}", h.far.requests());
    assert_eq!(puts_of(&h.store, "a.txt").len(), 1, "the tags matched, so the object is copied");
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_stat_that_reports_the_object_gone_leaves_it_out_without_a_word() {
    let mut definition = pull_definition();
    definition.source.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    definition.flags.filter.metadata = vec![BatchJobKV { key: "x-amz-meta-team".to_string(), value: "core".to_string(), ..Default::default() }];
    let h = pull_run(definition);
    h.far.answer("GET", "list-type=2", plain_listing(&listed_plain("a.txt", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("HEAD", "/far-source/a.txt", Reply::error(http::StatusCode::NOT_FOUND, "NoSuchKey", "the object was removed while the bucket was listed"));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("an object that went away is not a failure of the job");

    assert!(reads_of(&h.far, "a.txt").is_empty(), "an object the source no longer has is never read: {:?}", h.far.requests());
    assert!(puts_of(&h.store, "a.txt").is_empty(), "an object the source no longer has is never written");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 0), "a vanished object is counted neither way");
    assert!(info.complete, "the job still finishes: {}", info.failure_reason);
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_stat_the_source_refuses_with_the_wrong_method_leaves_the_object_out() {
    let mut definition = pull_definition();
    definition.source.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    definition.flags.filter.metadata = vec![BatchJobKV { key: "x-amz-meta-team".to_string(), value: "core".to_string(), ..Default::default() }];
    let h = pull_run(definition);
    h.far.answer("GET", "list-type=2", plain_listing(&listed_plain("a.txt", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("HEAD", "/far-source/a.txt", Reply::error(http::StatusCode::METHOD_NOT_ALLOWED, "MethodNotAllowed", "this source does not answer HEAD"));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a source that cannot be statted is not a failure of the job");

    assert!(puts_of(&h.store, "a.txt").is_empty(), "an object whose metadata cannot be read is left out of the copy");
    assert_eq!(h.run.progress.read().objects, 0, "the object the filter cannot judge is not copied");
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_stat_that_fails_is_a_reason_to_leave_the_object_out() {
    let mut definition = pull_definition();
    definition.source.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    definition.flags.filter.metadata = vec![BatchJobKV { key: "x-amz-meta-team".to_string(), value: "core".to_string(), ..Default::default() }];
    let h = pull_run(definition);
    h.far.answer("GET", "list-type=2", plain_listing(&listed_plain("a.txt", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("HEAD", "/far-source/a.txt", Reply::error(http::StatusCode::INTERNAL_SERVER_ERROR, "InternalError", "the source cannot stat its objects"));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("an unreadable object is left to the next run of the job");

    assert!(reads_of(&h.far, "a.txt").is_empty(), "the object is not copied on the strength of a listing alone");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 0), "an object the job could not judge is counted neither way");
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn an_object_the_tag_filter_excludes_is_never_read() {
    let mut definition = pull_definition();
    definition.flags.filter.tags = vec![BatchJobKV { key: "env".to_string(), value: "prod".to_string(), ..Default::default() }];
    let h = pull_run(definition);
    h.far.answer("GET", "versions=", versions_listing(&listed_version("a.txt", "v1", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("an excluded object is not a failure");

    assert!(reads_of(&h.far, "a.txt").is_empty(), "an object the filter leaves out is never read from the source: {:?}", h.far.requests());
    assert!(puts_of(&h.store, "a.txt").is_empty(), "an excluded object is never written here");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 0), "a left out object is not counted at all");
    assert!(info.complete, "the job completes: {}", info.failure_reason);
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_write_this_cluster_keeps_under_object_lock_is_skipped_and_counted() {
    let h = pull_run(pull_definition());
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    h.store.locked_writes.lock().unwrap().insert("a.txt".to_string());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &pulled("a.txt", "v1", "0123456789abcdef0123456789abcdef", 5), 1, &stop).await;

    let info = h.run.progress.snapshot();
    assert_eq!(info.versions_skipped_locked, 1, "a version this cluster keeps under lock is skipped, and counted as skipped");
    assert_eq!((info.objects, info.objects_failed), (0, 0), "a locked version is neither copied nor failed");
    assert!(!ctx.cause_err().is_some(), "a locked version does not end the attempt");
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_write_this_cluster_refuses_fails_the_version() {
    let h = pull_run(pull_definition());
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    h.store.bad_writes.lock().unwrap().insert("a.txt".to_string());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &pulled("a.txt", "v1", "0123456789abcdef0123456789abcdef", 5), 1, &stop).await;

    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 1), "a write the cluster refuses is a failure of this version");
    assert_eq!((info.bucket.as_str(), info.object.as_str()), ("", ""), "a failed version does not move the progress marker of the job");
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_prefix_whose_listing_fails_ends_the_attempt_before_the_next_prefix() {
    let mut definition = pull_definition();
    definition.source.prefix = BatchJobPrefix(vec!["bad/".to_string(), "good/".to_string()]);
    let h = pull_run(definition);
    h.far.answer("GET", "prefix=bad", Reply::error(http::StatusCode::INTERNAL_SERVER_ERROR, "InternalError", "the source cannot list this prefix"));
    h.far.answer("GET", "prefix=good", versions_listing(&listed_version("good/a.txt", "v1", "0123456789abcdef0123456789abcdef", 5)));
    let ctx = Ctx::background();

    let error = h.run.clone().run(&ctx).await.expect_err("a prefix that cannot be listed is handed back to the pool");
    assert!(is_batch_job_unavailable(&error), "the outage of one prefix pauses the job: {error}");

    let listed = h.far.requests().into_iter().filter(|asked| asked.uri.contains("prefix=good")).collect::<Vec<_>>();
    assert_eq!(listed.len(), 1, "the walk goes on to the next prefix: {listed:?}");
    assert!(reads_of(&h.far, "good/a.txt").is_empty(), "the attempt is already over, so the objects of the next prefix are not scheduled: {:?}", h.far.requests());
    assert!(puts_of(&h.store, "good/a.txt").is_empty(), "nothing of the second prefix is copied");
}

// ---------------------------------------------------------------------------
// What a push removes at the target: a delete marker, a purged key, a multipart version.
// ---------------------------------------------------------------------------

// The tags of a source object are read for the tag filter; when the source will not answer that
// question, the object is left out of the copy exactly as an unreadable stat leaves it out.
#[tokio::test(flavor = "multi_thread")]
pub(super) async fn tags_the_source_will_not_answer_leave_the_object_out() {
    let mut definition = pull_definition();
    definition.source.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    definition.flags.filter.tags = vec![BatchJobKV { key: "env".to_string(), value: "prod".to_string(), ..Default::default() }];
    let h = pull_run(definition);
    h.far.answer("GET", "list-type=2", plain_listing(&listed_plain("a.txt", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("GET", "tagging=", Reply::error(http::StatusCode::INTERNAL_SERVER_ERROR, "InternalError", "the source cannot read the tags of its object"));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("an object whose tags cannot be read is not a failure of the job");

    let asked = reads_of(&h.far, "a.txt");
    assert_eq!(asked.len(), 1, "the job asked one question about the object and left it there: {asked:?}");
    assert!(asked[0].uri.contains("tagging="), "the only question about the object is the tag question; its body is never read: {}", asked[0].uri);
    assert!(puts_of(&h.store, "a.txt").is_empty(), "an object whose tags are unreadable is never written here");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 0), "an object the job could not judge is counted neither way");
    assert!(info.complete, "the run still ends: {}", info.failure_reason);
}

// A tag read that only says the source does not answer that method is left unlogged, like the stat of a source
// that keeps its tags out of reach: the object is still left out of the copy.
#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_source_that_does_not_answer_the_tag_question_leaves_the_object_out() {
    let mut definition = pull_definition();
    definition.source.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    definition.flags.filter.tags = vec![BatchJobKV { key: "env".to_string(), value: "prod".to_string(), ..Default::default() }];
    let h = pull_run(definition);
    h.far.answer("GET", "list-type=2", plain_listing(&listed_plain("a.txt", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("GET", "tagging=", Reply::error(http::StatusCode::METHOD_NOT_ALLOWED, "MethodNotAllowed", "this source does not answer the tag question"));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a source that cannot answer for its tags is not a failure of the job");

    assert!(puts_of(&h.store, "a.txt").is_empty(), "an object the tag filter cannot be run against is left out");
    assert_eq!(h.run.progress.read().objects, 0, "the left out object is not counted as copied");
}

// The endpoint of the far end is turned into a client when the run begins: an endpoint with no scheme
// names no host, so the run stops there, before a single listing of the source is asked for.
#[tokio::test]
pub(super) async fn a_target_endpoint_with_no_scheme_stops_the_run_before_it_begins() {
    let mut definition = push_definition();
    definition.target.endpoint = "target.example.com".to_string();
    let far = Remote::new();
    let app = state_with_policies(TestIam::holding("worker-key", UserIdentity { credentials: account(), ..Default::default() }), Arc::new(TestBatchPolicies { mapped: Some(allow_push_start()), ..Default::default() }));
    app.repl.set_instance_transport(far.clone());
    app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Versioning(crate::internal::bucket::versioning::Versioning::default()))));
    let store = Arc::new(BatchObjects::default());
    {
        let mut buckets = store.buckets.lock().unwrap();
        buckets.insert("photos".to_string());
        buckets.insert("archive".to_string());
    }

    let mut job = BatchJobRequest { id: "job-14".to_string(), replicate: Some(definition), ctx: Ctx::background(), ..Default::default() };
    job.submitter = Some(Arc::new(new_batch_job_submitter_with(&AuthCtx::of(app), &account()).expect("a job records who submitted it")));
    let job = Arc::new(job);

    let error = match ReplicationRun::begin(job.replicate.as_ref().expect("a replicate job"), &Ctx::background(), store.clone(), job.clone(), app).await {
        Ok(Some(_)) => panic!("an endpoint with no scheme names no host to build a client for"),
        Ok(None) => panic!("the job was refused before its endpoint was read"),
        Err(error) => error,
    };
    assert_eq!(s3c::to_error_response(&error).code, "InvalidEndpoint", "the job says the endpoint of the target is not an address: {error}");
    assert!(store.walks.lock().unwrap().is_empty(), "a run that never began walked nothing");
}

// The worker count of a replication run comes from the server environment, read once per attempt, so a
// server configured with a count that is not a number is exercised in a child of the test binary.
pub(super) const BROKEN_WORKERS_CHILD: &str = "S3LITE_BATCH_REPLICATION_BROKEN_WORKERS_UNIT_CHILD";

pub(super) const BROKEN_WORKERS_TEST: &str = "batch_handlers::replication_run::replication_run::replication_run_tests::a_run_of_a_server_configured_with_a_broken_worker_count_never_starts_an_attempt";
