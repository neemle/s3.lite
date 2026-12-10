use super::*;

#[tokio::test]
async fn a_rotation_definition_that_asks_for_sse_s3_is_accepted_as_it_is() {
    let app = app_with_kms();
    let store = store();
    let job = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };
    let rotate = rotation(SSES3, "");

    rotate.ensure_valid(app.host_ports(), &Ctx::background(), &job, &*store).await.expect("an SSE-S3 rotation of an existing bucket is a valid job");
}

#[tokio::test]
async fn an_encryption_that_is_neither_sse_s3_nor_sse_kms_is_not_a_rotation() {
    let app = app_with_kms();

    let unknown = BatchJobKeyRotateEncryption { type_: BatchKeyRotationType("sse-c".into()), ..Default::default() };
    let error = unknown.ensure_valid(app.host_ports()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a key rotation changes the server key, not a customer one: {error}");

    let spaces = BatchJobKeyRotateEncryption { type_: SSEKMS, key: " key ".to_string(), ..Default::default() };
    let error = spaces.ensure_valid(app.host_ports()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &crypto::SseError::InvalidEncryptionKeyID), "a key id with spaces is a typo, not a key: {error}");
}

#[tokio::test]
async fn an_sse_kms_rotation_asks_the_kms_whether_it_knows_the_key() {
    let app = app_with_kms();

    let context = base64::engine::general_purpose::STANDARD.encode(br#"{"team":"blue"}"#);
    let with_key = BatchJobKeyRotateEncryption { type_: SSEKMS, key: "batch-key".to_string(), context, ..Default::default() };
    with_key.validate(app.host_ports()).await.expect("the builtin key is there, so the job may name it");

    let unknown_key = BatchJobKeyRotateEncryption { type_: SSEKMS, key: "no-such-key".to_string(), ..Default::default() };
    let error = unknown_key.ensure_valid(app.host_ports()).await.unwrap_err();
    assert!(!error.to_string().is_empty(), "the KMS said it does not know that key: {error}");
}

#[tokio::test]
async fn a_filter_entry_without_a_key_and_a_negative_retry_are_refused() {
    let app = app_with_kms();
    let store = store();
    let job = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };

    let mut rotate = rotation(SSES3, "");
    rotate.flags.filter.tags = vec![BatchJobKV { value: "pick*".to_string(), ..Default::default() }];
    let error = rotate.ensure_valid(app.host_ports(), &Ctx::background(), &job, &*store).await.unwrap_err();
    assert!(error.to_string().contains("key can't be empty"), "a tag filter without a key matches nothing: {error}");

    let mut rotate = rotation(SSES3, "");
    rotate.flags.filter.metadata = vec![BatchJobKV { value: "image/*".to_string(), ..Default::default() }];
    let error = rotate.ensure_valid(app.host_ports(), &Ctx::background(), &job, &*store).await.unwrap_err();
    assert!(error.to_string().contains("key can't be empty"), "a metadata filter without a key matches nothing: {error}");

    let mut rotate = rotation(SSES3, "");
    rotate.flags.retry.attempts = -1;
    let error = rotate.ensure_valid(app.host_ports(), &Ctx::background(), &job, &*store).await.unwrap_err();
    assert!(error.to_string().contains("Invalid arguments specified"), "a negative number of attempts is not a retry plan: {error}");

    let mut rotate = rotation(SSES3, "");
    rotate.flags.filter.tags = vec![BatchJobKV { key: "name".to_string(), ..Default::default() }];
    rotate.ensure_valid(app.host_ports(), &Ctx::background(), &job, &*store).await.expect("a filter that names its key is accepted");
}

#[tokio::test]
async fn a_rotation_job_whose_report_says_it_is_done_is_never_run_again() {
    let app = state_with_authz();
    let store = store();
    let rotate = rotation(SSES3, "");
    let job = submitted_rotation_job(app);
    let mut info = BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), complete: true, ..Default::default() };
    info.update_after(&Ctx::background(), &*store, Duration::from_secs(0), &job).await.expect("the report of a finished job is on the volume");

    rotate.start(&Ctx::background(), store.clone(), job, app).await.expect("a finished job ends without running");
    assert!(store.walks.lock().unwrap().is_empty(), "the bucket of a finished job is not walked again");
}

#[tokio::test]
async fn an_sse_kms_rotation_of_a_deployment_without_a_kms_is_not_refused_here() {
    let context = base64::engine::general_purpose::STANDARD.encode(br#"{"team":"blue"}"#);
    let with_context = BatchJobKeyRotateEncryption { type_: SSEKMS, key: "batch-key".to_string(), context, ..Default::default() };

    let context = with_context.validate(app_without_kms().host_ports()).await.expect("a deployment without a KMS cannot probe the key, so validation only reads the context");
    assert_eq!(context.0.get("team").map(String::as_str), Some("blue"), "the context of the job is still the context the rotation will use");
}

#[tokio::test]
async fn a_rotation_context_that_is_not_a_base64_map_is_refused_before_the_key_is_probed() {
    let app = app_with_kms();

    let broken = BatchJobKeyRotateEncryption { type_: SSEKMS, key: "batch-key".to_string(), context: "not base64 !!".to_string(), ..Default::default() };
    let error = broken.validate(app.host_ports()).await.expect_err("the context of a job is stored base64 encoded, so it has to decode");

    assert!(!error.to_string().is_empty(), "the decode error is what the job is told: {error}");
}

#[tokio::test]
async fn a_rotation_job_that_has_never_run_walks_its_bucket_and_settles_its_report() {
    let app = state_with_start_authz();
    let store = store();
    let rotate = rotation(SSES3, "");
    let job = submitted_rotation_job(app);
    let report = BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), ..Default::default() }.get_job_report_path().expect("a key rotation job writes a rotation report");

    rotate.start(&Ctx::background(), store.clone(), job, app).await.expect("a job that never ran starts a run");

    assert_eq!(*store.walks.lock().unwrap(), vec![("photos".to_string(), String::new())], "the run walks the whole bucket of the job");
    assert!(store.documents.lock().unwrap().contains_key(&report), "the run left the state of the job in the meta volume");
    assert!(store.copies.lock().unwrap().is_empty(), "a bucket with no version rotated nothing");
}

#[tokio::test]
async fn an_sse_kms_rotation_naming_a_key_this_deployment_does_not_have_is_refused_before_it_starts() {
    let app = app_with_kms();
    let store = store();
    let job = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };

    let rotate = rotation(SSEKMS, "no-such-key");
    let error = rotate.ensure_valid(app.host_ports(), &Ctx::background(), &job, &*store).await.expect_err("the submitter named a key the KMS of this server does not hold");
    assert!(!error.to_string().is_empty(), "the KMS says it does not know that key: {error}");
}

#[tokio::test]
async fn a_rotation_of_a_run_that_has_stopped_never_takes_the_name_lock_of_its_version() {
    let app = app_with_kms();
    app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Versioning(versioning::Versioning::default()))));
    let store = store();
    let ctx = Ctx::background();
    ctx.cancel();

    let submitter = BatchJobSubmitter::default();
    let rotate = rotation(SSES3, "");
    let error = rotate.key_rotate(&ctx, &*store, sse_s3_version(), BatchActor { app, sub: &submitter }).await.expect_err("a run that is over takes no lock of its own");
    assert!(error.to_string().contains("cancel"), "the name lock is refused for a run that has stopped: {error}");
    assert!(store.copies.lock().unwrap().is_empty() && store.write_paths.lock().unwrap().is_empty(), "a version whose name lock was never taken is neither read nor rewritten");
}

#[tokio::test]
async fn a_rotation_job_whose_progress_cannot_be_read_never_starts_a_run() {
    let app = state_with_start_authz();
    let store = store();
    let rotate = rotation(SSES3, "");
    let job = submitted_rotation_job(app);
    let report = BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), ..Default::default() }.get_job_report_path().expect("a key rotation job writes a rotation report");
    store.bad_reads.lock().unwrap().insert(report);

    let error = rotate.start(&Ctx::background(), store.clone(), job, app).await.expect_err("a run that cannot read the progress of its job does not start");
    assert!(error.to_string().contains("loading job progress"), "the job says which step of its start failed: {error}");
    assert!(store.walks.lock().unwrap().is_empty(), "the bucket of the job was never walked");
}

