use super::*;

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_started_job_walks_its_source_and_settles_its_report() {
    let h = push_run_def(vec![stored("a.txt", 5)], &[("a.txt", "hello")], Arc::new(TestBatchPolicies { mapped: Some(allow_push_start()), ..Default::default() }), 1, push_definition());
    let ctx = Ctx::background();

    h.run.replication.start(&ctx, h.store.clone(), h.run.job.clone(), h.app).await.expect("the pool starts the job and it runs to its end");

    let put = asked_of(&h.far, "PUT");
    assert_eq!(put.len(), 1, "starting a job copies what its walk lists: {:?}", h.far.requests());
    assert_eq!(put[0].uri, "https://target.example.com/archive/a.txt?versionId=v1", "the version of the source is put at the target: {}", put[0].uri);

    let report = h.run.job.get_job_report_path().expect("a replicate job keeps a replicate report");
    let mut saved = BatchJobInfo::default();
    saved.load_by_path(&Ctx::background(), &*h.store, &report).await.expect("the started job saves its report");
    assert!(saved.complete, "the saved report says the job is done: {}", saved.failure_reason);
    assert_eq!(saved.objects, 1, "the report counts the version it copied");
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_job_whose_report_is_complete_starts_as_nothing_to_do() {
    let h = push_run(vec![stored("a.txt", 5)], &[("a.txt", "hello")]);
    let ctx = Ctx::background();
    h.run.clone().run(&ctx).await.expect("a clean attempt completes the job");
    let put_before = asked_of(&h.far, "PUT").len();
    let walked = h.store.walks.lock().unwrap().len();

    h.run.replication.start(&ctx, h.store.clone(), h.run.job.clone(), h.app).await.expect("a job that is already done starts as nothing to do");

    assert_eq!(asked_of(&h.far, "PUT").len(), put_before, "a complete job copies nothing again: {:?}", h.far.requests());
    assert_eq!(h.store.walks.lock().unwrap().len(), walked, "a complete job never walks its source again");
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_job_that_pulls_begins_by_reading_its_source() {
    let h = pull_run_with(pull_definition(), Arc::new(TestBatchPolicies::default()));
    h.far.answer("GET", "", versions_listing(""));

    let started = begun(&h).await.expect("a pull asks nothing of a local bucket to begin");
    let run = Arc::new(started.expect("the job has something left to run"));
    assert!(matches!(run.direction, Direction::Pull), "a job whose source names a credential and an endpoint reads from that source");

    let ctx = Ctx::background();
    run.clone().run(&ctx).await.expect("an attempt that found no version of the source completes the job");

    let asked = h.far.requests();
    assert!(!asked.is_empty(), "the run listed the remote source of the job");
    assert!(asked.iter().all(|asked| asked.uri.contains("source.example.com")), "a pull asks the endpoint of its source, never that of its target: {:?}", asked.iter().map(|asked| asked.uri.clone()).collect::<Vec<_>>());
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_key_of_the_source_that_cannot_be_listed_ends_the_walk_before_the_next_prefix() {
    let mut definition = push_definition();
    definition.source.prefix = BatchJobPrefix(vec!["a/".to_string(), "b/".to_string()]);
    let h = push_run_def(Vec::new(), &[], Arc::new(TestBatchPolicies { mapped: Some(allow_push_start()), ..Default::default() }), 1, definition);
    *h.store.walk_item_error.lock().unwrap() = true;
    let ctx = Ctx::background();

    let error = h.run.clone().run(&ctx).await.expect_err("a key of the source that cannot be listed is handed back to the pool");
    assert!(is_batch_job_unavailable(&error), "the outage of one drive pauses the job: {error}");

    let walked = h.store.walks.lock().unwrap().clone();
    assert_eq!(walked.iter().map(|(_, prefix)| prefix.as_str()).collect::<Vec<_>>(), vec!["a/", "b/"], "the walk of the next prefix is already running when the listing of the first one fails");
    assert!(h.far.requests().is_empty(), "an attempt that is already over schedules nothing of the next prefix: {:?}", h.far.requests());
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_source_that_answers_the_listing_with_401_refuses_the_job() {
    let h = pull_run(pull_definition());
    h.far.only("GET", "versions=", Reply::error(http::StatusCode::UNAUTHORIZED, "AccessDenied", "the source does not know the credential of the job"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a refusal is the outcome of the run, not an error");

    let info = h.run.progress.snapshot();
    assert!(info.refused(), "a source that rejects the credential of the job refuses it: {}", info.failure_reason);
    assert!(info.failure_reason.contains("source listing denied"), "the refusal says what was denied: {}", info.failure_reason);
    assert!(puts_of(&h.store, "a.txt").is_empty(), "a refused listing copies nothing: {:?}", h.store.write_paths.lock().unwrap());
    let listed = h.far.requests().into_iter().filter(|asked| asked.uri.contains("versions=")).collect::<Vec<_>>();
    assert_eq!(listed.len(), 1, "a refused listing is not tried again by the run itself: {:?}", listed.iter().map(|asked| asked.uri.clone()).collect::<Vec<_>>());
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_filter_on_the_storage_class_alone_copies_straight_from_the_listing() {
    let mut definition = pull_definition();
    definition.source.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    definition.flags.filter.metadata = vec![BatchJobKV { key: "x-amz-storage-class".to_string(), value: "STANDARD".to_string(), ..Default::default() }];
    let h = pull_run(definition);
    let entry = "<Contents><Key>a.txt</Key><LastModified>2023-11-14T22:13:20.000Z</LastModified><ETag>\"0123456789abcdef0123456789abcdef\"</ETag><Size>5</Size><StorageClass>STANDARD</StorageClass></Contents>";
    h.far.answer("GET", "list-type=2", plain_listing(entry));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a pull filtered on the storage class completes");

    assert!(asked_of(&h.far, "HEAD").is_empty(), "a listing of an S3 service reports the storage class, so the object is never statted for it: {:?}", h.far.requests());
    let puts = puts_of(&h.store, "a.txt");
    assert_eq!(puts.len(), 1, "the object of the listing matches the storage class the job filters on, so it is copied");
    assert_eq!(h.run.progress.read().objects, 1, "the copied object is counted done");
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_source_version_sealed_for_sse_s3_is_written_encrypted_here() {
    let h = pull_run(pull_definition());
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);
    let mut source = pulled("a.txt", "v1", "0123456789abcdef0123456789abcdef", 5);
    source.user_defined.insert(crypto::META_SEALED_KEY_S3.to_string(), "a-sealed-object-key".to_string());

    h.run.replicate_object(&ctx, &source, 1, &stop).await;

    let puts = puts_of(&h.store, "a.txt");
    assert_eq!(puts.len(), 1, "a version the source keeps encrypted is still copied: {:?}", h.store.write_paths.lock().unwrap());
    assert!(puts[0].server_side_encryption.is_some(), "the copy is written encrypted, as the source version was");
    assert_eq!(h.run.progress.read().objects, 1, "the encrypted copy is counted done");
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_pulled_marker_of_a_job_that_involves_s3_is_left_out_entirely() {
    let mut definition = pull_definition();
    definition.target.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3;
    let policies = Arc::new(TestBatchPolicies { mapped: Some(allow_pull_writes()), ..Default::default() });
    let h = pull_run_with(definition, policies.clone());
    h.far.only("GET", "versions=", versions_listing(&listed_marker("a.txt", "v2")));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a job that copies nothing still settles its attempt");

    assert!(h.store.delete_options.lock().unwrap().is_empty(), "a marker of a job that involves S3 is never written here: {:?}", h.store.write_paths.lock().unwrap());
    assert!(reads_of(&h.far, "a.txt").is_empty(), "the skipped marker is not read from the source either: {:?}", h.far.requests());
    assert!(policies.asked.read().is_empty(), "a marker the job leaves out is not even authorized: {:?}", policies.asked_versions.read().clone());
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.delete_markers, info.delete_markers_failed), (0, 0, 0), "the skipped marker is counted neither copied nor failed");
    assert!(info.complete, "with the marker left out the job had nothing left to do");
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_pull_into_a_bucket_that_keeps_versions_is_authorized_without_naming_one() {
    let mut definition = pull_definition();
    definition.source.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    let policies = Arc::new(TestBatchPolicies { mapped: Some(allow_pull_writes()), ..Default::default() });
    let h = pull_run_with(definition, policies.clone());
    h.app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Versioning(crate::internal::bucket::versioning::Versioning { status: "Enabled".to_string(), ..Default::default() }))));
    h.far.answer("GET", "list-type=2", plain_listing(&listed_plain("a.txt", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a pull into a bucket that versions its keys completes");

    let puts = puts_of(&h.store, "a.txt");
    assert_eq!(puts.len(), 1, "the object of the S3 source is copied into the versioned target");
    assert_eq!(puts[0].version_id, "", "the source had no version ID for the write to keep");
    assert!(puts[0].versioned, "the target keeps the copy as a version of the key");
    let asked = policies.asked_versions.read().clone();
    assert!(!asked.is_empty(), "the write is authorized before it happens");
    assert!(asked.iter().all(|(_, version)| version.is_none()), "a write the target gives a new version is authorized without naming a version: {asked:?}");
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn the_walk_of_the_source_hands_over_only_the_versions_its_filter_takes() {
    let mut definition = push_definition();
    definition.flags.filter.metadata = vec![BatchJobKV { key: "x-amz-meta-team".to_string(), value: "core".to_string(), ..Default::default() }];
    let mut kept = version("kept.txt", "v1", 5);
    kept.user_defined.insert("x-amz-meta-team".to_string(), "core".to_string());
    let mut skipped = version("other.txt", "v1", 5);
    skipped.user_defined.insert("x-amz-meta-team".to_string(), "design".to_string());
    let h = push_run_def(vec![kept, skipped], &[("kept.txt", "hello"), ("other.txt", "world")], Arc::new(TestBatchPolicies { mapped: Some(allow_push_start()), ..Default::default() }), 1, definition);
    *h.store.walk_applies_filter.lock().unwrap() = true;
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a push that filters its source completes");

    let put = asked_of(&h.far, "PUT");
    assert_eq!(put.len(), 1, "only the version matching the filter of the job reaches the target: {:?}", h.far.requests());
    assert!(put[0].uri.contains("/archive/kept.txt"), "the version the filter took is the one copied: {}", put[0].uri);
    assert_eq!(h.run.progress.read().objects, 1, "the version the filter left out is neither copied nor counted");
}

// --- what one failed step of a pull costs: a denied write, a refusing target, an unreadable source ---

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_marker_the_submitter_may_not_replicate_refuses_the_pull() {
    let h = pull_run_with(pull_definition(), Arc::new(TestBatchPolicies::default()));
    h.far.only("GET", "versions=", versions_listing(&listed_marker("a.txt", "v2")));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a refusal is the outcome of the run, not an error");

    assert!(h.store.delete_options.lock().unwrap().is_empty(), "a marker the submitter may not write is never written here");
    let info = h.run.progress.snapshot();
    assert!(info.refused(), "a submitter without the write is a decision, not a failure: {}", info.failure_reason);
    assert!(info.failure_reason.contains("not allowed s3:DeleteObject"), "the refusal names the action that was denied: {}", info.failure_reason);
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_target_that_refuses_the_replicated_marker_fails_that_marker() {
    let h = pull_run(pull_definition());
    *h.store.pull_delete_error.lock().unwrap() = true;
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);
    let mut marker = pulled("a.txt", "v2", "", 0);
    marker.delete_marker = true;

    h.run.replicate_object(&ctx, &marker, 1, &stop).await;

    let asked = h.store.delete_options.lock().unwrap().clone();
    assert_eq!(asked.len(), 1, "the marker write was asked of the target once: {:?}", h.store.write_paths.lock().unwrap());
    assert_eq!((asked[0].0.as_str(), asked[0].1.as_str()), ("photos", "a.txt"), "the marker is removed in the target bucket of the job");
    assert_eq!(asked[0].2.version_id, "v2", "the target is asked to remove the marker under its own version ID");
    let info = h.run.progress.snapshot();
    assert_eq!((info.delete_markers, info.delete_markers_failed), (0, 1), "the marker that could not be written is a failure: {:?}", info);
    assert!(ctx.cause_err().is_none(), "a target that refuses one marker does not stop the whole run");
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_target_whose_lock_configuration_cannot_be_read_fails_the_copy_before_any_read() {
    let h = pull_run(pull_definition());
    h.app.buckets.bucket_object_lock_sys.svc_set(Some(Arc::new(ObjectLock { enabled: false, broken: true })));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &pulled("a.txt", "v1", "0123456789abcdef0123456789abcdef", 5), 1, &stop).await;

    assert!(reads_of(&h.far, "a.txt").is_empty(), "the bytes of a version whose lock rules are unknown are never fetched: {:?}", h.far.requests());
    assert!(puts_of(&h.store, "a.txt").is_empty(), "nothing is written under an unknown lock configuration");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 1), "the version is counted failed: {:?}", info);
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_version_the_submitter_may_not_write_here_is_never_read_from_the_source() {
    let h = pull_run_with(pull_definition(), Arc::new(TestBatchPolicies::default()));
    h.far.answer("GET", "versions=", versions_listing(&listed_version("a.txt", "v1", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a refusal ends the run");

    assert!(reads_of(&h.far, "a.txt").is_empty(), "the bytes of a version that is not allowed here are not fetched: {:?}", h.far.requests());
    assert!(puts_of(&h.store, "a.txt").is_empty(), "a denied write writes nothing");
    let info = h.run.progress.snapshot();
    assert!(info.refused(), "the submitter without the write refuses the job: {}", info.failure_reason);
    assert!(info.failure_reason.contains("not allowed s3:PutObject"), "the write that was denied is named: {}", info.failure_reason);
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn an_e_tag_that_is_not_a_part_count_fails_the_version_without_reading_it() {
    let h = pull_run(pull_definition());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &pulled("big.bin", "v3", "0123456789abcdef0123456789abcdef-two", 9), 1, &stop).await;

    assert!(h.store.uploads.lock().unwrap().is_empty(), "a version whose ETag names no part count starts no upload");
    assert!(reads_of(&h.far, "big.bin").is_empty(), "the source is not read for a version whose ETag cannot be understood: {:?}", h.far.requests());
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 1), "the version with the unreadable ETag failed: {:?}", info);
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_source_that_cannot_answer_the_read_of_a_version_fails_that_version() {
    let h = pull_run(pull_definition());
    h.far.answer("GET", "/far-source/a.txt", Reply::error(http::StatusCode::INTERNAL_SERVER_ERROR, "InternalError", "the source cannot read the version"));
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &pulled("a.txt", "v1", "0123456789abcdef0123456789abcdef", 5), 1, &stop).await;

    assert!(puts_of(&h.store, "a.txt").is_empty(), "a version that could not be read is not written");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 1), "the unreadable version is counted failed: {:?}", info);
    assert!(ctx.cause_err().is_none(), "a version that could not be read fails only itself: the run is not stopped");
}
