use super::*;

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
async fn a_record_the_store_says_is_not_there_counts_as_removed() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let job = BatchJobRequest { id: "gone".to_string(), ..Default::default() };
    let answers: [fn() -> anyhow::Error; 2] = [
        || crate::ConfigError::NotFound.into(),
        || s3lite_types::cmd::ObjectNotFound::default().into(),
    ];

    for answer in answers {
        *store.delete_error.lock().unwrap() = Some(answer);
        job.delete(&ctx, &store).await.expect("there was nothing left to remove");
    }
}

#[tokio::test]
async fn a_store_that_refuses_the_delete_is_reported() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    *store.delete_error.lock().unwrap() = Some(|| anyhow::anyhow!("the meta volume is not writable"));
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
