use super::*;

#[test]
fn the_kind_of_the_job_is_the_section_it_defines() {
    assert_eq!(replicate_job().type_(), admin_types::BATCH_JOB_REPLICATE);

    let mut rotate = BatchJobRequest { id: "job-2".to_string(), ..Default::default() };
    rotate.key_rotate = Some(BatchJobKeyRotateV1::default());
    assert_eq!(rotate.type_(), admin_types::BATCH_JOB_KEY_ROTATE);

    let mut expire = BatchJobRequest { id: "job-3".to_string(), ..Default::default() };
    expire.expire = Some(BatchJobExpire::default());
    assert_eq!(expire.type_(), admin_types::BATCH_JOB_EXPIRE);
}

#[test]
fn a_job_that_defines_no_section_is_of_an_unknown_kind() {
    let job = BatchJobRequest { id: "job-0".to_string(), ..Default::default() };
    assert_eq!(job.type_().string(), "unknown", "the answer is the word the admin API prints");
    assert_ne!(job.type_(), admin_types::BatchJobType::default(), "unknown is not the empty job type");
}

#[test]
fn the_report_of_a_job_lies_under_its_id_by_kind() {
    assert_eq!(replicate_job().get_job_report_path().unwrap(), "batch-jobs/reports/job-1/batch-replicate.bin");

    let mut rotate = BatchJobRequest { id: "job-2".to_string(), ..Default::default() };
    rotate.key_rotate = Some(BatchJobKeyRotateV1::default());
    assert_eq!(rotate.get_job_report_path().unwrap(), format!("batch-jobs/reports/job-2/{BATCH_KEY_ROTATION_NAME}"));

    let mut expire = BatchJobRequest { id: "job-3".to_string(), ..Default::default() };
    expire.expire = Some(BatchJobExpire::default());
    assert_eq!(expire.get_job_report_path().unwrap(), format!("batch-jobs/reports/job-3/{BATCH_EXPIRE_NAME}"));
}

#[test]
fn a_job_of_no_kind_has_no_report_to_write() {
    let error = BatchJobRequest::default().get_job_report_path().expect_err("no kind, no report file name");
    assert_eq!(error.to_string(), "unknown job type");
}

#[test]
fn the_copy_that_leaves_the_server_holds_no_secret_of_the_definition() {
    let redacted = replicate_job().redacted().unwrap();
    let replicate = redacted.replicate.as_ref().expect("the definition is still there");

    assert_eq!(replicate.source.creds.access_key, "AKIAORIGIN", "an access key is not a secret");
    assert_eq!(replicate.source.creds.secret_key, REDACTED_TEXT);
    assert_eq!(replicate.source.creds.session_token, REDACTED_TEXT);
    assert_eq!(replicate.target.creds.access_key, "AKIAARCHIVE");
    assert_eq!(replicate.target.creds.secret_key, REDACTED_TEXT);
    assert_eq!(replicate.target.creds.session_token, "", "an unset credential stays unset instead of looking redacted");
    assert_eq!(replicate.flags.notify.token, REDACTED_TEXT);
    assert_eq!(replicate.flags.notify.endpoint, "https://example.invalid/notify", "where the job reports to is not a secret");
    assert_eq!(replicate.source.bucket, "origin");
    assert_eq!(redacted.id, "job-1");
    assert_eq!(redacted.user, "alice");
}

#[test]
fn the_copy_drops_the_submitter_while_the_job_keeps_it() {
    let mut job = replicate_job();
    job.submitter = Some(Arc::new(BatchJobSubmitter { version: 1, type_: "user".to_string(), access_key: "AKIALICE".to_string(), parent_user: "alice".to_string(), ..Default::default() }));

    let redacted = job.redacted().unwrap();
    assert!(redacted.submitter.is_none(), "the credential the job acts as never leaves the server");
    assert!(job.submitter.is_some(), "the job itself is unchanged: a run still needs its submitter");
    assert_eq!(job.replicate.as_ref().unwrap().source.creds.secret_key, "secret-of-the-origin", "and its secrets");
}

#[test]
fn the_notification_token_of_a_rotation_and_of_an_expiration_is_redacted_too() {
    let mut rotate = BatchJobRequest { id: "job-2".to_string(), ..Default::default() };
    let mut key_rotate = BatchJobKeyRotateV1::default();
    key_rotate.bucket = "sealed".to_string();
    key_rotate.flags.notify.token = "Bearer rotate-secret".to_string();
    rotate.key_rotate = Some(key_rotate);
    let redacted = rotate.redacted().unwrap();
    assert_eq!(redacted.key_rotate.as_ref().unwrap().flags.notify.token, REDACTED_TEXT);
    assert_eq!(redacted.key_rotate.as_ref().unwrap().bucket, "sealed");

    let mut expire = BatchJobRequest { id: "job-3".to_string(), ..Default::default() };
    let mut expire_cfg = BatchJobExpire::default();
    expire_cfg.bucket = "logs".to_string();
    expire_cfg.notification_cfg.token = "Bearer expire-secret".to_string();
    expire.expire = Some(expire_cfg);
    let redacted = expire.redacted().unwrap();
    assert_eq!(redacted.expire.as_ref().unwrap().notification_cfg.token, REDACTED_TEXT);
    assert_eq!(redacted.expire.as_ref().unwrap().bucket, "logs");
}

#[test]
fn a_job_with_nothing_to_hide_comes_back_as_a_copy_of_itself() {
    let job = BatchJobRequest { id: "job-4".to_string(), user: "bob".to_string(), ..Default::default() };
    let redacted = job.redacted().unwrap();
    assert_eq!(redacted.id, job.id);
    assert_eq!(redacted.user, job.user);
    assert!(redacted.replicate.is_none() && redacted.key_rotate.is_none() && redacted.expire.is_none(), "a job with no section keeps none");
}

#[tokio::test]
async fn a_valid_job_is_written_once_under_its_id() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let store = store_that_knows("logs");
    let mut job = expire_job();

    job.save(&app, &ctx, &store).await.expect("a valid expire job is saved");

    assert_eq!(get_job_path(&job), JOB_RECORD, "the record of a job lies under its id");
    assert_eq!(*store.write_paths.lock().unwrap(), vec![JOB_RECORD.to_string()], "and it is written exactly once");
    let record = &store.documents.lock().unwrap()[JOB_RECORD];
    assert!(!record.starts_with(BATCH_JOB_ENVELOPE.as_bytes()), "a job that names no submitter is stored bare");
}

#[tokio::test]
async fn the_record_of_a_job_reads_back_as_the_same_job() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let store = store_that_knows("logs");
    let mut job = expire_job();
    job.submitter = Some(Arc::new(BatchJobSubmitter { version: 1, type_: "user".to_string(), access_key: "AKIALICE".to_string(), parent_user: "alice".to_string(), ..Default::default() }));

    job.save(&app, &ctx, &store).await.expect("a job with a submitter is saved");
    assert!(store.documents.lock().unwrap()[JOB_RECORD].starts_with(BATCH_JOB_ENVELOPE.as_bytes()), "a job with a submitter is saved behind the envelope");

    let mut loaded = BatchJobRequest::default();
    loaded.load(&ctx, &store, JOB_RECORD).await.expect("the envelope is understood");
    assert_eq!(loaded.id, "clean-logs");
    assert_eq!(loaded.user, "alice");
    assert_eq!(loaded.type_(), admin_types::BATCH_JOB_EXPIRE);
    assert_eq!(loaded.expire.as_ref().expect("the definition came back").bucket, "logs");
    assert!(loaded.replicate.is_none() && loaded.key_rotate.is_none(), "the other sections stay absent");
}

#[tokio::test]
async fn a_record_that_was_never_written_is_no_such_job() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();

    let error = BatchJobRequest::default().load(&ctx, &store, "batch-jobs/gone").await.expect_err("nothing is stored under that name");
    assert!(s3lite_errkit::has(&error, &BatchError::NoSuchJob), "the admin API answers this with the no-such-job error");
}

#[tokio::test]
async fn a_store_that_cannot_read_is_not_reported_as_a_missing_job() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    store.documents.lock().unwrap().insert(JOB_RECORD.to_string(), b"a record that is there".to_vec());
    store.bad_reads.lock().unwrap().insert(JOB_RECORD.to_string());

    let error = BatchJobRequest::default().load(&ctx, &store, JOB_RECORD).await.expect_err("the read of the record failed");
    assert_eq!(error.to_string(), "metadata read failed");
    assert!(!s3lite_errkit::has(&error, &BatchError::NoSuchJob), "a failing drive is not a job that does not exist");
}

#[tokio::test]
async fn an_envelope_the_server_does_not_know_is_refused() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    store.documents.lock().unwrap().insert(JOB_RECORD.to_string(), b"SILO-BATCH\x03".to_vec());

    let error = BatchJobRequest::default().load(&ctx, &store, JOB_RECORD).await.expect_err("a newer envelope must not be guessed at");
    assert!(s3lite_errkit::has(&error, &BatchError::InvalidBatchJobManifest));
    assert!(error.to_string().contains("unsupported batch job envelope version"), "the answer says which envelope is unknown: {error}");
}

#[tokio::test]
async fn a_record_that_is_not_a_job_is_refused() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    store.documents.lock().unwrap().insert(JOB_RECORD.to_string(), vec![0xc1, 0x01, 0x02]);

    let error = BatchJobRequest::default().load(&ctx, &store, JOB_RECORD).await.expect_err("the bytes are not msgpack of a job");
    assert!(s3lite_errkit::has(&error, &BatchError::InvalidBatchJobManifest));
}
