use super::*;

#[tokio::test]
async fn a_rotation_job_without_a_notification_endpoint_notifies_nothing() {
    let app = app_without_kms();
    let rotate = BatchJobKeyRotateV1::default();
    let info = BatchJobInfo { job_id: "job-1".to_string(), ..Default::default() };

    rotate.notify(&app.repl, &Ctx::background(), &info).await.expect("without an endpoint there is nothing to notify");
}

#[test]
fn a_rotation_asks_to_read_the_version_and_to_write_it_back_under_the_same_version() {
    let rotate = rotation(SSES3, "");
    let requests = rotate.rotate_authz_requests(&sse_s3_version());

    let asked: Vec<(String, String)> = requests.iter().map(|request| (request.action.to_string(), request.version_id.clone())).collect();
    assert_eq!(asked, vec![("s3:GetObject".to_string(), "v-1".to_string()), ("s3:GetObjectVersion".to_string(), "v-1".to_string()), ("s3:PutObject".to_string(), "v-1".to_string())], "a rotation reads the version and puts it again in place");
    assert!(requests.iter().all(|request| request.bucket == "photos" && request.object == "a.jpg" && request.tags == "env=prod"), "every action is taken on the version as it is tagged");
    assert!(requests[..2].iter().all(|request| request.values.is_empty()), "a read brings no encryption of its own");
    assert!(!requests[2].values.is_empty(), "the write says what encryption it leaves behind");
}

#[test]
fn a_version_without_an_id_is_the_null_version_for_every_action() {
    let rotate = rotation(SSES3, "");
    let listed = ObjectInfo { name: "a.jpg".to_string(), ..Default::default() };

    let requests = rotate.rotate_authz_requests(&listed);
    assert_eq!(requests.len(), 3);
    assert!(requests.iter().all(|request| request.version_id == NULL_VERSION_ID), "a bucket without versions holds the null version");
}

#[test]
fn an_sse_s3_version_is_written_back_as_sse_s3() {
    let rotate = rotation(SSES3, "");

    let values = rotate.rewrite_encryption_values(&sse_s3_version());
    assert_eq!(encryption_of(&values).as_deref(), Some(xhttp::AMZ_ENCRYPTION_AES), "the same kind of encryption, with a new key");
    assert_eq!(values.len(), 1, "SSE-S3 names no key");
}

#[test]
fn a_job_that_asks_for_sse_kms_names_the_key_it_gives() {
    let rotate = rotation(SSEKMS, "my-key");

    let values = rotate.rewrite_encryption_values(&sse_s3_version());
    assert_eq!(encryption_of(&values).as_deref(), Some(xhttp::AMZ_ENCRYPTION_KMS), "a migration to SSE-KMS is authorized as SSE-KMS");
    assert_eq!(kms_key_of(&values).as_deref(), Some("my-key"), "the key the job names is the key the write must use");
}

#[test]
fn a_job_that_asks_for_sse_kms_without_a_key_leaves_the_default_key() {
    let rotate = rotation(SSEKMS, "");

    let values = rotate.rewrite_encryption_values(&sse_s3_version());
    assert_eq!(encryption_of(&values).as_deref(), Some(xhttp::AMZ_ENCRYPTION_KMS));
    assert_eq!(values.len(), 1, "a job that names no key asks for the default one");
}

#[test]
fn an_sse_kms_version_keeps_being_authorized_as_sse_kms() {
    let rotate = rotation(SSEKMS, "");

    let values = rotate.rewrite_encryption_values(&sse_kms_version());
    assert_eq!(encryption_of(&values).as_deref(), Some(xhttp::AMZ_ENCRYPTION_KMS), "the version is already SSE-KMS, whatever the job asked for");
    assert_eq!(values.len(), 1, "a job without a key does not name one");
}

#[test]
fn an_unencrypted_version_is_not_rotatable_and_says_so() {
    let rotate = rotation(SSES3, "");
    let plain = ObjectInfo { name: "a.jpg".to_string(), ..Default::default() };

    let error = rotate.check_rotatable(&plain).unwrap_err();
    assert!(s3lite_errkit::has(&error, &EncryptionError::InvalidEncryptionParameters), "there is no key to replace: {error}");
}

#[test]
fn an_sse_kms_version_is_not_rotated_by_a_job_that_asks_for_sse_s3() {
    let rotate = rotation(SSES3, "");

    let error = rotate.check_rotatable(&sse_kms_version()).unwrap_err();
    assert!(s3lite_errkit::has(&error, &EncryptionError::InvalidEncryptionParameters), "a job may not drop the customer's KMS key: {error}");
}

#[test]
fn the_rotation_remembers_whether_the_version_it_rotates_is_sse_kms() {
    let s3_job = rotation(SSES3, "");
    let kms_job = rotation(SSEKMS, "");

    assert_eq!(s3_job.check_rotatable(&sse_s3_version()).expect("an SSE-S3 version is rotatable"), false, "an SSE-S3 version is rotated with the default key");
    assert_eq!(kms_job.check_rotatable(&sse_kms_version()).expect("an SSE-KMS version is rotatable by an SSE-KMS job"), true, "an SSE-KMS version keeps its KMS kind");
}

#[tokio::test]
async fn a_delete_marker_and_an_already_purged_version_are_left_alone() {
    let app = app_without_kms();
    let store = store();
    let ctx = Ctx::background();
    let submitter = BatchJobSubmitter::default();
    let actor = BatchActor { app, sub: &submitter };
    let rotate = rotation(SSES3, "");

    let marker = ObjectInfo { name: "a.jpg".to_string(), delete_marker: true, ..Default::default() };
    rotate.key_rotate(&ctx, &*store, marker, actor).await.expect("a delete marker has no key to rotate");
    let purged = ObjectInfo { name: "b.jpg".to_string(), version_purge_status: s3lite_bucket_rules::domain::bucket_rules::replication::VersionPurgeStatusType("COMPLETED".to_string()), ..Default::default() };
    rotate.key_rotate(&ctx, &*store, purged, actor).await.expect("a purged version is already gone");
    assert!(store.reads.lock().unwrap().is_empty() && store.write_paths.lock().unwrap().is_empty(), "nothing was read or written for a version that needs no rotation");
}

#[tokio::test]
async fn a_version_that_cannot_be_rotated_is_refused_before_anything_is_locked() {
    let app = app_without_kms();
    let store = store();
    let submitter = BatchJobSubmitter::default();
    let rotate = rotation(SSES3, "");

    let plain = ObjectInfo { name: "a.jpg".to_string(), ..Default::default() };
    let error = rotate.key_rotate(&Ctx::background(), &*store, plain, BatchActor { app, sub: &submitter }).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &EncryptionError::InvalidEncryptionParameters), "an unencrypted version has no key to rotate: {error}");
}

#[tokio::test]
async fn a_job_of_another_api_version_or_without_a_bucket_is_not_a_rotation() {
    let app = app_with_kms();
    let store = store();
    let job = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };

    let other_version = BatchJobKeyRotateV1 { api_version: "v2".to_string(), bucket: "photos".to_string(), ..Default::default() };
    let error = other_version.ensure_valid(app.host_ports(), &Ctx::background(), &job, &*store).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "only v1 of the job is understood: {error}");

    let no_bucket = BatchJobKeyRotateV1 { api_version: BATCH_KEY_ROTATE_API_VERSION.to_string(), ..Default::default() };
    let error = no_bucket.ensure_valid(app.host_ports(), &Ctx::background(), &job, &*store).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a rotation without a source bucket rotates nothing: {error}");
}

#[tokio::test]
async fn a_rotation_of_a_bucket_that_is_not_there_is_refused_with_its_own_message() {
    let app = app_with_kms();
    let job = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };
    let rotate = rotation(SSES3, "");

    let error = rotate.ensure_valid(app.host_ports(), &Ctx::background(), &job, &BatchObjects::default()).await.unwrap_err();
    assert!(error.to_string().contains("The specified source bucket does not exist"), "the submitter is told which part of its job is wrong: {error}");
}

#[tokio::test]
async fn a_bucket_index_that_cannot_answer_is_an_error_and_not_a_missing_bucket() {
    let app = app_with_kms();
    let store = store();
    *store.bucket_error.lock().unwrap() = true;
    let job = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };
    let rotate = rotation(SSES3, "");

    let error = rotate.ensure_valid(app.host_ports(), &Ctx::background(), &job, &*store).await.unwrap_err();
    assert_eq!(error.to_string(), "the bucket index is not readable", "the outage of the store is reported as it is: {error}");
}

#[tokio::test]
async fn a_rotation_that_asks_for_a_key_needs_a_kms() {
    let app = app_without_kms();
    let store = store();
    let job = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };
    let rotate = rotation(SSES3, "");

    let error = rotate.ensure_valid(app.host_ports(), &Ctx::background(), &job, &*store).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &EncryptionError::KMSNotConfigured), "the server cannot re-encrypt anything without a KMS: {error}");
}
