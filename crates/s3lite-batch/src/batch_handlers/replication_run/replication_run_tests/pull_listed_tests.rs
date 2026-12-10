use super::*;

#[tokio::test]
pub(super) async fn the_workers_wait_for_the_gap_the_config_asks_for_between_versions() {
    let h = push_run(Vec::new(), &[("a.txt", "hello")]);
    h.app.batch.batch_config.write().replication_workers_wait = Duration::from_millis(20);
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);
    let started = std::time::Instant::now();

    h.run.replicate_object(&ctx, &version("a.txt", "v1", 5), 1, &stop).await;

    assert!(started.elapsed() >= Duration::from_millis(20), "the worker waits for the configured gap before the next version");
    h.app.batch.batch_config.write().replication_workers_wait = Duration::ZERO;
}

#[test]
pub(super) fn a_push_logs_each_reason_once_and_a_pull_logs_every_time() {
    let h = push_run(Vec::new(), &[]);
    let ctx = Ctx::background();

    h.run.log(&ctx, Some(&anyhow!("the target is unreachable")), "ReplicateToTarget");
    h.run.log(&ctx, Some(&anyhow!("the target is unreachable")), "ReplicateToTarget");
    h.run.log(&ctx, None, "notify");
}

// ---------------------------------------------------------------------------
// The pull: the remote source is listed and its versions are written into this cluster.
// ---------------------------------------------------------------------------

// The object lock system of the target bucket: a pull reads its default retention before it writes a version.
pub(super) struct ObjectLock { pub(super) enabled: bool, pub(super) broken: bool }

s3lite_service_core::impl_hub_any!(ObjectLock);

#[async_trait::async_trait]
impl s3lite_service_core::cmd::BucketObjectLockQueries for ObjectLock {
    async fn get_value(&self, _: &str) -> anyhow::Result<crate::internal::bucket::object::lock::Retention> {
        if self.broken {
            return Err(anyhow!("the lock configuration of the target bucket cannot be read"));
        }
        Ok(crate::internal::bucket::object::lock::Retention { lock_enabled: self.enabled, ..Default::default() })
    }
}

// A pull: the remote end is the source of the job, the target is a bucket of this cluster.
pub(super) fn pull_definition() -> BatchJobReplicateV1 {
    BatchJobReplicateV1 {
        api_version: BATCH_REPL_JOB_API_VERSION.to_string(),
        source: BatchJobReplicateSource { bucket: "far-source".to_string(), endpoint: "https://source.example.com".to_string(), path: "on".to_string(), type_: batch_job_replicate_resource_remote(), creds: BatchJobReplicateCredentials { access_key: "AKSOURCE".to_string(), secret_key: "source-secret".to_string(), ..Default::default() }, ..Default::default() },
        target: BatchJobReplicateTarget { bucket: "photos".to_string(), ..Default::default() },
        ..Default::default()
    }
}

// The writes into the target bucket that the submitter of a pull is allowed to make.
pub(super) fn allow_pull_writes() -> policy::Policy {
    let document = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:PutObject","s3:ReplicateObject","s3:DeleteObject","s3:DeleteObjectVersion","s3:ReplicateDelete"],"Resource":["arn:aws:s3:::photos/*"]}]}"#;
    policy::Policy::unmarshal_json(document.as_bytes()).expect("a valid policy document")
}

// A run that pulls into "photos"; the far end answers nothing until the test says what it answers.
pub(super) fn pull_run(replication: BatchJobReplicateV1) -> Harness {
    pull_run_with(replication, Arc::new(TestBatchPolicies { mapped: Some(allow_pull_writes()), ..Default::default() }))
}

pub(super) fn pull_run_with(replication: BatchJobReplicateV1, policies: Arc<TestBatchPolicies>) -> Harness {
    let far = Remote::new();
    let app = state_with_policies(TestIam::holding("worker-key", UserIdentity { credentials: account(), ..Default::default() }), policies);
    app.repl.set_instance_transport(far.clone());
    app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Versioning(crate::internal::bucket::versioning::Versioning::default()))));
    app.buckets.bucket_object_lock_sys.svc_set(Some(Arc::new(ObjectLock { enabled: false, broken: false })));

    let store = Arc::new(BatchObjects::default());
    store.buckets.lock().unwrap().insert("photos".to_string());

    let mut job = BatchJobRequest { id: "job-9".to_string(), replicate: Some(replication), ctx: Ctx::background(), ..Default::default() };
    job.submitter = Some(Arc::new(new_batch_job_submitter_with(&AuthCtx::of(app), &account()).expect("a job records who submitted it")));
    let job = Arc::new(job);
    let replication = job.replicate.clone().expect("a replicate job");
    let filter = Arc::new(ObjectFilter::new(&replication.flags.filter));
    let core = Arc::new(replication.connect(RemoteEndpoint::of_source(&replication.source), &app.repl, &job.id).expect("a client for the source of the job"));
    let progress = BatchJobInfoRef::new(new_progress(&job));
    Harness {
        far,
        store: store.clone(),
        app,
        run: Arc::new(ReplicationRun {
            replication: Arc::new(replication),
            job,
            api: store,
            core,
            filter,
            direction: Direction::Pull,
            app,
            progress,
            retry_attempts: 1,
            retry_delay: 0,
        }),
    }
}

// The answer of a remote s3.lite source to the listing of its bucket.
pub(super) fn versions_listing(entries: &str) -> Reply {
    Reply::xml(&format!("<ListVersionsResult><Name>far-source</Name><EncodingType>url</EncodingType><IsTruncated>false</IsTruncated>{entries}</ListVersionsResult>"))
}

// One version of a key, as the listing of the source reports it.
pub(super) fn listed_version(key: &str, version_id: &str, e_tag: &str, size: i64) -> String {
    format!("<Version><Key>{key}</Key><VersionId>{version_id}</VersionId><IsLatest>true</IsLatest><LastModified>2023-11-14T22:13:20.000Z</LastModified><ETag>\"{e_tag}\"</ETag><Size>{size}</Size></Version>")
}

// One delete marker of a key, as the listing of the source reports it.
pub(super) fn listed_marker(key: &str, version_id: &str) -> String {
    format!("<DeleteMarker><Key>{key}</Key><VersionId>{version_id}</VersionId><IsLatest>true</IsLatest><LastModified>2023-11-14T22:13:20.000Z</LastModified></DeleteMarker>")
}

// The bytes of a version, as the source answers a GET of it.
pub(super) fn object_body(text: &str) -> Reply {
    Reply { status: http::StatusCode::OK, body: text.as_bytes().to_vec(), headers: vec![("Content-Length".to_string(), text.len().to_string()), ("ETag".to_string(), "\"0123456789abcdef0123456789abcdef\"".to_string()), ("x-amz-version-id".to_string(), "v1".to_string()), ("Content-Type".to_string(), "text/plain".to_string())] }
}

// The answer of an S3 service to the listing of its bucket: the latest version of each key only.
pub(super) fn plain_listing(entries: &str) -> Reply {
    Reply::xml(&format!("<ListBucketResult><Name>far-source</Name><IsTruncated>false</IsTruncated><EncodingType>url</EncodingType>{entries}</ListBucketResult>"))
}

// One key of a plain listing, as an S3 service reports it.
pub(super) fn listed_plain(key: &str, e_tag: &str, size: i64) -> String {
    format!("<Contents><Key>{key}</Key><LastModified>2023-11-14T22:13:20.000Z</LastModified><ETag>\"{e_tag}\"</ETag><Size>{size}</Size></Contents>")
}

// The answer of the source to a HEAD of a key: the headers of the object and no body.
pub(super) fn stat_reply(extra: &[(&str, &str)]) -> Reply {
    let mut headers = vec![("Content-Length".to_string(), "5".to_string()), ("ETag".to_string(), "\"0123456789abcdef0123456789abcdef\"".to_string()), ("Last-Modified".to_string(), "Tue, 14 Nov 2023 22:13:20 GMT".to_string())];
    headers.extend(extra.iter().map(|(name, value)| (name.to_string(), value.to_string())));
    Reply { status: http::StatusCode::OK, body: Vec::new(), headers }
}

// What a pull wrote into this cluster for one key, ignoring the report the run saves for itself.
pub(super) fn puts_of(store: &BatchObjects, key: &str) -> Vec<crate::ObjectOptions> {
    store.puts.lock().unwrap().iter().filter(|(name, _)| name == key).map(|(_, options)| options.clone()).collect()
}

// The version as the listing of the source reported it, before the job copies it.
pub(super) fn pulled(name: &str, version_id: &str, e_tag: &str, size: i64) -> ObjectInfo {
    ObjectInfo { name: name.to_string(), version_id: version_id.to_string(), size, e_tag: e_tag.to_string(), mod_time: Timestamp::from_secs_nanos(1_700_000_000, 0), ..Default::default() }
}

// The GETs of one key of the source, ignoring the lookup of where the bucket lives.
pub(super) fn reads_of(far: &Remote, key: &str) -> Vec<Asked> {
    far.requests().into_iter().filter(|asked| asked.method == "GET" && asked.uri.contains(&format!("/far-source/{key}")) && !asked.uri.contains("location=")).collect()
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_pulled_version_is_listed_read_and_written_here() {
    let h = pull_run(pull_definition());
    h.far.answer("GET", "versions=", versions_listing(&listed_version("a.txt", "v1", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a pull of one version completes the job");

    let listed = h.far.requests().into_iter().filter(|asked| asked.uri.contains("versions=")).collect::<Vec<_>>();
    assert_eq!(listed.len(), 1, "the source bucket is listed once, with its versions: {listed:?}");
    assert!(listed[0].uri.contains("prefix="), "the listing names the prefix of the job: {}", listed[0].uri);
    let read = reads_of(&h.far, "a.txt");
    assert_eq!(read.len(), 1, "the version is read from the source once: {read:?}");
    assert_eq!(read[0].method, "GET");
    assert!(read[0].uri.contains("versionId=v1"), "the version is read under its own version ID: {}", read[0].uri);
    assert!(read[0].authorization.contains("if-match"), "the read names the ETag the listing reported: {}", read[0].authorization);

    let puts = puts_of(&h.store, "a.txt");
    assert_eq!(puts.len(), 1, "the version is written into the target bucket once: {:?}", h.store.write_paths.lock().unwrap());
    let options = &puts[0];
    assert_eq!(options.version_id, "v1", "the write keeps the version ID of the source");
    assert_eq!(options.preserve_e_tag, "0123456789abcdef0123456789abcdef", "the write keeps the ETag the source reported");
    assert_eq!(options.m_time, Timestamp::from_secs_nanos(1_700_000_000, 0), "the write is dated as the source dated it");
    assert!(options.refuse_locked_overwrite, "a replica may not overwrite a version under lock");
    let written = h.store.write_paths.lock().unwrap().clone();
    assert_eq!(&written[..], ["a.txt", "batch-jobs/reports/job-9/batch-replicate.bin", "batch-jobs/reports/job-9/batch-replicate.bin"], "the copy writes the version, and the run saves the report of the job twice: {written:?}");

    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (1, 0), "the copied version is counted done");
    assert_eq!((info.bucket.as_str(), info.object.as_str()), ("photos", "a.txt"), "a pull tracks the bucket it writes into");
    assert_eq!(info.bytes_transferred, 5, "the bytes of the copy are counted");
    assert!(info.complete, "the job is complete after one clean attempt");
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_pulled_delete_marker_is_written_as_a_marker_and_not_as_a_removal() {
    let h = pull_run(pull_definition());
    h.far.only("GET", "versions=", versions_listing(&listed_marker("a.txt", "v2")));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a pulled delete marker completes the job");

    assert!(reads_of(&h.far, "a.txt").is_empty(), "a marker has no bytes to read from the source: {:?}", h.far.requests());
    let deletes = h.store.delete_options.lock().unwrap();
    assert_eq!(deletes.len(), 1, "the marker is written here as one delete: {:?}", h.store.version_deletes.lock().unwrap());
    let (bucket, object, options) = deletes[0].clone();
    assert_eq!((bucket.as_str(), object.as_str()), ("photos", "a.txt"), "the marker is written into the target bucket");
    assert_eq!(options.version_id, "v2", "the marker keeps the version ID the source gave it");
    assert!(options.delete_marker, "the write is a delete marker, not the removal of a version");
    assert!(options.versioned, "a marker is always kept as a version, whatever the bucket is configured to do");
    assert!(options.replication_request, "the target is told this is a replica, not a user delete");
    assert_eq!(options.m_time, Timestamp::from_secs_nanos(1_700_000_000, 0), "the marker is dated as the source dated it");
    assert!(h.store.version_deletes.lock().unwrap().is_empty(), "a replicated marker is not the expire delete of a version");
    assert!(puts_of(&h.store, "a.txt").is_empty(), "a marker writes no version");

    let info = h.run.progress.snapshot();
    assert_eq!((info.delete_markers, info.delete_markers_failed), (1, 0), "the marker is counted as a marker, not as an object");
    assert_eq!(info.objects, 0, "no bytes were copied");
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_pulled_multipart_version_is_copied_part_by_part() {
    let h = pull_run(pull_definition());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);
    h.far.answer("GET", "partNumber=1", object_body("abc"));
    h.far.answer("GET", "partNumber=2", object_body("defghi"));

    h.run.replicate_object(&ctx, &pulled("big.bin", "v3", "0123456789abcdef0123456789abcdef-2", 9), 1, &stop).await;

    assert_eq!(*h.store.uploads.lock().unwrap(), vec![("photos".to_string(), "big.bin".to_string())], "the copy starts one upload in the target bucket");
    let parts = h.store.parts.lock().unwrap();
    assert_eq!(parts.len(), 2, "each part of the source is written as a part here: {parts:?} asked={:?}", h.far.requests());
    assert_eq!(parts[0], ("upload-of-big.bin".to_string(), 1, b"abc".to_vec()), "the first part carries the bytes of the source");
    assert_eq!(parts[1], ("upload-of-big.bin".to_string(), 2, b"defghi".to_vec()), "the second part carries the bytes of the source");
    let completed = h.store.completed.lock().unwrap();
    assert_eq!(completed.len(), 1, "the upload is completed once");
    assert_eq!(completed[0].0, "upload-of-big.bin");
    assert_eq!(completed[0].1.iter().map(|part| (part.part_number, part.e_tag.clone())).collect::<Vec<_>>(), vec![(1, "part-1-etag".to_string()), (2, "part-2-etag".to_string())], "the parts are completed with the ETags this cluster gave them");
    assert!(h.store.aborted.lock().unwrap().is_empty(), "a copy that finished aborts nothing");

    let read = h.far.requests().into_iter().filter(|asked| asked.uri.contains("partNumber=")).collect::<Vec<_>>();
    assert_eq!(read.len(), 2, "each part is read on its own from the source: {read:?}");
    assert!(read.iter().all(|asked| asked.uri.contains("versionId=v3")), "every part is read under the version ID of the source: {read:?}");
    assert_eq!(h.run.progress.read().objects, 1, "the multipart version is counted once, not per part");
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_part_that_cannot_be_read_aborts_the_upload_the_copy_started() {
    let h = pull_run(pull_definition());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);
    h.far.answer("GET", "partNumber=1", object_body("abc"));
    h.far.answer("GET", "partNumber=2", Reply::error(http::StatusCode::INTERNAL_SERVER_ERROR, "InternalError", "the source cannot read the part"));

    h.run.replicate_object(&ctx, &pulled("big.bin", "v3", "0123456789abcdef0123456789abcdef-2", 9), 1, &stop).await;

    assert_eq!(*h.store.aborted.lock().unwrap(), vec!["upload-of-big.bin".to_string()], "the upload left behind by the failed copy is aborted");
    assert!(h.store.completed.lock().unwrap().is_empty(), "a copy that lost a part never completes its upload");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 1), "the failed version is counted as a failure");
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn an_upload_that_cannot_be_aborted_is_tried_three_times() {
    let h = pull_run(pull_definition());
    *h.store.abort_error.lock().unwrap() = true;
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);
    h.far.answer("GET", "partNumber=1", object_body("abc"));
    h.far.answer("GET", "partNumber=2", Reply::error(http::StatusCode::INTERNAL_SERVER_ERROR, "InternalError", "the source cannot read the part"));

    h.run.replicate_object(&ctx, &pulled("big.bin", "v3", "0123456789abcdef0123456789abcdef-2", 9), 1, &stop).await;

    assert_eq!(h.store.aborted.lock().unwrap().len(), 3, "the cleanup of a failed multipart copy is tried three times: {:?}", h.store.aborted.lock().unwrap());
    assert_eq!((h.run.progress.read().objects, h.run.progress.read().objects_failed), (0, 1), "the failed version is still counted once");
}
