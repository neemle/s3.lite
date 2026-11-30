//! What a batch job says about itself before it is ever run: its kind, the report it will write, and the copy that leaves the server.
#![warn(unused_must_use)]
use super::*;
use crate::batch_handlers::REDACTED_TEXT;

fn replicate_job() -> BatchJobRequest {
    let mut job = BatchJobRequest { id: "job-1".to_string(), user: "alice".to_string(), ..Default::default() };
    let mut replicate = BatchJobReplicateV1::default();
    replicate.api_version = "v1".to_string();
    replicate.source.bucket = "origin".to_string();
    replicate.source.creds.access_key = "AKIAORIGIN".to_string();
    replicate.source.creds.secret_key = "secret-of-the-origin".to_string();
    replicate.source.creds.session_token = "token-of-the-origin".to_string();
    replicate.target.bucket = "archive".to_string();
    replicate.target.creds.access_key = "AKIAARCHIVE".to_string();
    replicate.target.creds.secret_key = "secret-of-the-archive".to_string();
    replicate.flags.notify.endpoint = "https://example.invalid/notify".to_string();
    replicate.flags.notify.token = "Bearer notify-secret".to_string();
    job.replicate = Some(replicate);
    job
}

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

// The same job as a document in the meta volume: what the server writes, reads back and removes.
use crate::batch_expire::MAX_BATCH_RULES;
use crate::batch_objects_tests::BatchObjects;
use crate::BatchJobExpireFilter;

const JOB_RECORD: &str = "batch-jobs/clean-logs";

fn expire_job() -> BatchJobRequest {
    let mut job = BatchJobRequest { id: "clean-logs".to_string(), user: "alice".to_string(), ..Default::default() };
    let mut expire = BatchJobExpire::default();
    expire.api_version = "v1".to_string();
    expire.bucket = "logs".to_string();
    job.expire = Some(expire);
    job
}

fn store_that_knows(bucket: &str) -> BatchObjects {
    let store = BatchObjects::default();
    store.buckets.lock().unwrap().insert(bucket.to_string());
    store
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

#[tokio::test]
async fn a_record_without_a_job_id_is_refused() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    store.documents.lock().unwrap().insert(JOB_RECORD.to_string(), BatchJobRequest::default().encode_msg(Vec::new()));

    let error = BatchJobRequest::default().load(&ctx, &store, JOB_RECORD).await.expect_err("a job without an id cannot be addressed");
    assert!(error.to_string().contains("missing job ID"), "{error}");
}

#[tokio::test]
async fn a_job_that_defines_nothing_is_never_written() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let store = BatchObjects::default();

    let error = BatchJobRequest::default().save(&app, &ctx, &store).await.expect_err("there is no definition to save");
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument));
    assert!(store.write_paths.lock().unwrap().is_empty(), "the store is not touched");
}

#[tokio::test]
async fn an_unknown_expire_api_version_is_refused_before_anything_is_written() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let store = store_that_knows("logs");
    let mut job = expire_job();
    job.expire.as_mut().expect("the job defines an expiration").api_version = "v2".to_string();

    let error = job.save(&app, &ctx, &store).await.expect_err("only the v1 definition is understood");
    assert_eq!(error.to_string(), "Unsupported batch expire API version");
    assert!(store.write_paths.lock().unwrap().is_empty(), "a job that is not valid never reaches the store");
}

#[tokio::test]
async fn an_expire_job_for_a_bucket_that_is_not_there_is_refused() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let mut job = expire_job();

    let error = job.ensure_valid(&app, &ctx, &store).await.expect_err("the source bucket of the job must exist");
    assert_eq!(error.to_string(), "The specified source bucket does not exist");
}

#[tokio::test]
async fn a_bucket_lookup_that_fails_is_not_reported_as_a_missing_bucket() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let store = store_that_knows("logs");
    *store.bucket_error.lock().unwrap() = true;
    let mut job = expire_job();

    let error = job.ensure_valid(&app, &ctx, &store).await.expect_err("the bucket index could not be read");
    assert_eq!(error.to_string(), "the bucket index is not readable", "an outage stays an outage");
}

#[tokio::test]
async fn more_rules_than_the_job_supports_are_refused() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let store = store_that_knows("logs");
    let mut job = expire_job();
    job.expire.as_mut().expect("the job defines an expiration").rules = vec![BatchJobExpireFilter::default(); MAX_BATCH_RULES + 1];

    let error = job.ensure_valid(&app, &ctx, &store).await.expect_err("one rule too many");
    assert_eq!(error.to_string(), format!("Too many rules. Batch expire job can't have more than {MAX_BATCH_RULES} rules"));
}

#[tokio::test]
async fn a_key_rotation_for_a_bucket_that_is_not_there_is_refused() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let mut job = BatchJobRequest { id: "reseal".to_string(), ..Default::default() };
    let mut rotate = BatchJobKeyRotateV1::default();
    rotate.api_version = "v1".to_string();
    rotate.bucket = "sealed".to_string();
    job.key_rotate = Some(rotate);

    let error = job.ensure_valid(&app, &ctx, &store).await.expect_err("the bucket whose keys are rotated must exist");
    assert_eq!(error.to_string(), "The specified source bucket does not exist");
}

#[tokio::test]
async fn deleting_a_job_removes_the_record_the_server_wrote() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let store = store_that_knows("logs");
    let mut job = expire_job();
    job.save(&app, &ctx, &store).await.expect("the job is saved");

    job.delete(&ctx, &store).await.expect("and can be deleted again");

    assert!(store.documents.lock().unwrap().get(JOB_RECORD).is_none(), "the record is gone");
    assert_eq!(store.deleted.lock().unwrap().iter().map(|(_, object)| object.as_str()).collect::<Vec<_>>(), vec![JOB_RECORD]);
}

#[tokio::test]
async fn deleting_a_record_that_is_not_there_changes_nothing() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let job = BatchJobRequest { id: "gone".to_string(), ..Default::default() };

    job.delete(&ctx, &store).await.expect("an exact prefix delete of nothing is not an error");
    assert_eq!(store.deleted.lock().unwrap().len(), 1, "the store was still asked once");
}

#[tokio::test]
async fn a_store_that_refuses_the_delete_is_reported() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    *store.delete_error.lock().unwrap() = true;
    let job = BatchJobRequest { id: "clean-logs".to_string(), ..Default::default() };

    let error = job.delete(&ctx, &store).await.expect_err("the meta volume refused the delete");
    assert_eq!(error.to_string(), "the meta volume is not writable");
}

#[tokio::test]
async fn the_replicate_section_of_a_job_is_the_one_that_answers_for_it() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let mut job = replicate_job();
    job.replicate.as_mut().expect("the job defines a replicate section").api_version = "v2".to_string();

    let error = job.ensure_valid(&app, &ctx, &store).await.expect_err("a replicate job of an API version the server does not run is refused");
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{error}");

    let error = job.save(&app, &ctx, &store).await.expect_err("the same refusal stops the record from being written");
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{error}");
    assert!(store.write_paths.lock().unwrap().is_empty(), "a refused job leaves nothing in the meta volume");
}

#[tokio::test]
async fn a_key_rotation_is_validated_by_its_own_section_before_it_is_written() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let mut job = BatchJobRequest { id: "reseal".to_string(), ..Default::default() };
    let mut rotate = BatchJobKeyRotateV1::default();
    rotate.api_version = "v1".to_string();
    rotate.bucket = "sealed".to_string();
    job.key_rotate = Some(rotate);

    let error = job.save(&app, &ctx, &store).await.expect_err("the bucket whose keys are rotated must exist before the record is written");
    assert_eq!(error.to_string(), "The specified source bucket does not exist");
    assert!(store.write_paths.lock().unwrap().is_empty(), "a refused rotation leaves nothing in the meta volume");
}

#[tokio::test]
async fn a_job_that_defines_no_section_has_nothing_to_validate() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let mut job = BatchJobRequest::default();

    let error = job.ensure_valid(&app, &ctx, &store).await.expect_err("there is no definition to validate");
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a job with no section is refused by validation as well as by the save that precedes it: {error}");
}
