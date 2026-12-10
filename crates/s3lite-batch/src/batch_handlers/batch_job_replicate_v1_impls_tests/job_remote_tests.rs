use super::*;

#[tokio::test]
async fn only_v1_of_a_replication_job_is_understood() {
    let mut job = push_job();
    job.api_version = "v2".to_string();
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "an unknown apiVersion is a bad request: {error}");
}

#[tokio::test]
async fn a_job_has_exactly_one_remote_end() {
    let mut job = push_job();
    job.source.endpoint = "http://source.example.com".to_string();
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a job copying between two remote ends is not a batch replication job: {error}");
}

#[tokio::test]
async fn a_job_without_credentials_cannot_sign_for_its_remote_end() {
    let mut job = push_job();
    job.target.creds = BatchJobReplicateCredentials::default();
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "no side of the job holds a key to sign with: {error}");
}

#[tokio::test]
async fn a_job_must_name_both_of_its_buckets() {
    let mut job = push_job();
    job.target.bucket = String::new();
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a job that does not say where it copies to copies nothing: {error}");
}

#[tokio::test]
async fn a_valid_job_keeps_a_client_for_its_remote_end() {
    let app = AppState::new();
    let far = far_end();
    app.repl.set_instance_transport(far.clone());
    let mut job = push_job();
    let request = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };

    job.ensure_valid(&app.repl, &Ctx::background(), &request, &*store()).await.expect("a job naming two existing buckets is accepted");
    assert!(job.clnt.is_some(), "the validated job keeps the client its run copies with");
    let asked = far.requests();
    assert_eq!(asked.len(), 2, "the local bucket is read from the drives and the remote one over the transport: {asked:?}");
    assert!(asked[1].uri.contains("archive"), "the far end is asked about the bucket of the job: {}", asked[1].uri);
}

#[tokio::test]
async fn a_local_bucket_that_is_not_there_is_reported_as_a_missing_source() {
    let app = AppState::new();
    let far = far_end();
    app.repl.set_instance_transport(far.clone());
    let mut job = push_job();
    let request = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };

    let absent = BatchObjects::default();
    let error = job.ensure_valid(&app.repl, &Ctx::background(), &request, &absent).await.err().expect("the source bucket of the job does not exist");
    let problem = error.downcast_ref::<BatchReplicationJobError>().expect("a batch job error naming the code the submitter sees");
    assert_eq!(problem.code, "NoSuchSourceBucket");
    assert!(far.requests().is_empty(), "the far end is not asked anything once the local bucket is known to be missing");
}

#[tokio::test]
async fn a_remote_bucket_that_is_not_there_is_reported_as_a_missing_target() {
    let app = AppState::new();
    let far = Remote::new();
    far.answer("GET", "versioning", Reply::error(http::StatusCode::NOT_FOUND, "NoSuchBucket", "the bucket is not there"));
    app.repl.set_instance_transport(far.clone());
    let mut job = push_job();
    let request = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };

    let error = job.ensure_valid(&app.repl, &Ctx::background(), &request, &*store()).await.err().expect("the target bucket of the job does not exist");
    let problem = error.downcast_ref::<BatchReplicationJobError>().expect("a batch job error naming the code the submitter sees");
    assert_eq!(problem.code, "NoSuchTargetBucket");
    assert_eq!(problem.http_status_code, 404);
}

#[tokio::test]
async fn a_versioned_source_does_not_copy_into_a_cluster_that_does_not_keep_versions() {
    let app = AppState::new();
    let far = far_end_unversioned();
    app.repl.set_instance_transport(far);
    let mut job = push_job();
    let api = store();
    *api.local_versioning.lock().unwrap() = true;
    let request = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };

    let error = job.ensure_valid(&app.repl, &Ctx::background(), &request, &*api).await.err().expect("the far end keeps no versions of what the source has");
    let problem = error.downcast_ref::<BatchReplicationJobError>().expect("a batch job error naming the code the submitter sees");
    assert_eq!(problem.code, "InvalidBucketState", "the source is versioned, the target must be too: {:?}", problem.description);
}

#[tokio::test]
async fn a_bucket_that_is_not_a_cluster_is_not_held_to_the_versioning_rule() {
    let app = AppState::new();
    let far = far_end();
    app.repl.set_instance_transport(far);
    let mut job = push_job();
    job.target.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    let api = store();
    *api.local_versioning.lock().unwrap() = true;
    let request = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };

    job.ensure_valid(&app.repl, &Ctx::background(), &request, &*api).await.expect("an S3 target is not asked whether it keeps versions of a versioned source");
}

#[tokio::test]
async fn credentials_come_with_the_endpoint_of_the_side_they_are_for() {
    let mut job = push_job();
    job.target.endpoint = String::new();
    job.source.endpoint = "http://source.example.com".to_string();
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a key for a side the job reaches locally signs nothing: {error}");
}

#[tokio::test]
async fn a_lookup_style_the_job_does_not_understand_is_refused() {
    let mut job = push_job();
    job.target.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    job.target.path = "sideways".to_string();
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "only on, off, auto or no path style is understood: {error}");
}

#[tokio::test]
async fn a_resource_type_that_is_not_known_is_refused() {
    let mut job = push_job();
    job.source.type_ = BatchJobReplicateResourceType("ftp".to_string().into());
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a job may copy from a cluster or from S3, not from anything else: {error}");
}

#[tokio::test]
async fn a_snowball_archive_of_zero_objects_is_refused() {
    let mut job = push_job();
    job.source.snowball.batch = Some(0);
    let error = refused(&mut job).await;
    assert!(error.to_string().contains("batch number"), "the job says which snowball setting is wrong: {error}");
}

#[tokio::test]
async fn a_snowball_size_that_is_not_a_size_is_refused() {
    let mut job = push_job();
    job.source.snowball.smaller_than = Some("ten bananas".to_string());
    let error = refused(&mut job).await;
    assert!(error.to_string().contains("ten bananas"), "the job says which size it could not read: {error}");
}

#[tokio::test]
async fn a_filter_entry_without_a_key_is_refused() {
    let mut job = push_job();
    job.flags.filter.metadata.push(BatchJobKV { key: String::new(), value: "jpeg".to_string(), ..Default::default() });
    let error = refused(&mut job).await;
    assert!(error.to_string().contains("key can't be empty"), "the filter entry without a key is named: {error}");
}

#[tokio::test]
async fn a_negative_retry_count_is_refused() {
    let mut job = push_job();
    job.flags.retry.attempts = -1;
    let error = refused(&mut job).await;
    assert!(error.to_string().contains("Invalid arguments"), "the retry block of the job is named: {error}");
}

#[tokio::test]
async fn a_negative_retry_delay_is_refused() {
    let mut job = push_job();
    job.flags.retry.delay = -1;
    let error = refused(&mut job).await;
    assert!(error.to_string().contains("Invalid arguments"), "the retry block of the job is named: {error}");
}

#[test]
fn a_push_asks_permission_for_every_read_of_the_version_it_copies() {
    let job = push_job();
    let object = ObjectInfo { name: "2024/a.jpg".to_string(), version_id: "v-one".to_string(), user_tags: "shot=studio".to_string(), user_defined: metadata(&[(xhttp::AMZ_OBJECT_LOCK_MODE, "GOVERNANCE"), (xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD, "ON")]), ..Default::default() };

    let requests = job.push_authz_requests(&object);
    let actions: Vec<String> = requests.iter().map(|request| request.action.to_string()).collect();
    assert_eq!(actions, vec!["s3:GetObject", "s3:GetObjectVersion", "s3:GetObjectTagging", "s3:GetObjectVersionTagging", "s3:GetObjectRetention", "s3:GetObjectLegalHold"], "the version, its tags, its retention and its legal hold are each read on their own");
    assert!(requests.iter().all(|request| request.bucket == "photos" && request.object == "2024/a.jpg" && request.version_id == "v-one" && request.tags == "shot=studio"), "every read is addressed to the exact version the push copies");
}

#[test]
fn a_push_of_a_plain_object_needs_only_the_two_reads() {
    let job = push_job();
    let object = ObjectInfo { name: "b.jpg".to_string(), ..Default::default() };

    let requests = job.push_authz_requests(&object);
    let actions: Vec<String> = requests.iter().map(|request| request.action.to_string()).collect();
    assert_eq!(actions, vec!["s3:GetObject", "s3:GetObjectVersion"], "with no tags and no lock metadata there is nothing else to read");
    assert_eq!(requests[0].version_id, NULL_VERSION_ID, "an object without a version id is addressed as the null version");
}

#[test]
fn a_retention_date_alone_makes_the_push_ask_for_the_retention() {
    let job = push_job();
    let object = ObjectInfo { name: "c.jpg".to_string(), version_id: "v-two".to_string(), user_defined: metadata(&[(xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2030-01-01T00:00:00.000Z")]), ..Default::default() };

    let actions: Vec<String> = job.push_authz_requests(&object).iter().map(|request| request.action.to_string()).collect();
    assert_eq!(actions, vec!["s3:GetObject", "s3:GetObjectVersion", "s3:GetObjectRetention"], "a version under retention is read for its retention, and a legal hold is not asked for");
}
