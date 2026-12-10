use super::*;

#[tokio::test]
async fn a_job_that_ends_reports_to_the_endpoint_it_was_given() {
    let app = AppState::new();
    let far = Remote::new();
    far.answer("POST", "hook.example.com", Reply::ok());
    app.repl.set_instance_transport(far.clone());

    let mut job = push_job();
    job.flags.notify.endpoint = "https://hook.example.com/batch".to_string();
    job.flags.notify.token = "Bearer notify-token".to_string();
    let info = BatchJobInfo { job_id: "job-7".to_string(), job_type: "replicate".to_string(), complete: true, ..Default::default() };

    job.notify(&app.repl, &Ctx::background(), &info).await.expect("the notification was accepted");
    let asked = far.requests();
    assert_eq!(asked.len(), 1, "one report per end of the job: {asked:?}");
    assert_eq!(asked[0].method, "POST");
    assert_eq!(asked[0].uri, "https://hook.example.com/batch");
    assert_eq!(asked[0].authorization, "Bearer notify-token", "the token of the job is sent as the Authorization header");
    let body = String::from_utf8(asked[0].body.clone()).expect("the job record is sent as JSON");
    assert!(body.contains("job-7"), "the report names the job it is about: {body}");
}

#[tokio::test]
async fn a_notification_endpoint_that_refuses_the_report_is_an_error_of_the_job() {
    let app = AppState::new();
    let far = Remote::new();
    far.answer("POST", "hook.example.com", Reply::error(http::StatusCode::SERVICE_UNAVAILABLE, "SlowDown", "no room here"));
    app.repl.set_instance_transport(far);

    let mut job = push_job();
    job.flags.notify.endpoint = "https://hook.example.com/batch".to_string();
    let info = BatchJobInfo { job_id: "job-7".to_string(), ..Default::default() };

    let error = job.notify(&app.repl, &Ctx::background(), &info).await.err().expect("only a 200 counts as delivered");
    assert_eq!(error.to_string(), "503 Service Unavailable", "the report says what the endpoint answered");
}

#[tokio::test]
async fn a_job_without_a_notification_endpoint_reports_to_nobody() {
    let app = AppState::new();
    let far = Remote::new();
    app.repl.set_instance_transport(far.clone());

    let job = push_job();
    job.notify(&app.repl, &Ctx::background(), &BatchJobInfo { job_id: "job-7".to_string(), ..Default::default() }).await.expect("a job with no endpoint has nothing to report");
    assert!(far.requests().is_empty(), "nothing is sent when the job names no endpoint");
}

#[tokio::test]
async fn a_pull_job_keeps_a_client_for_its_remote_source() {
    let app = AppState::new();
    let far = far_end();
    app.repl.set_instance_transport(far.clone());
    let mut job = pull_job();
    let api = store();
    *api.local_versioning.lock().unwrap() = true;
    let request = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };

    job.ensure_valid(&app.repl, &Ctx::background(), &request, &*api).await.expect("a pull naming an existing local bucket is accepted");
    assert!(job.clnt.is_some(), "the validated job keeps the client its run reads the source with");
    let asked = far.requests();
    assert_eq!(asked.len(), 2, "the local target is read from the drives and only the remote source over the transport: {asked:?}");
    assert!(asked[1].uri.contains("photos"), "the far end is asked about the source bucket of the job: {}", asked[1].uri);
    assert!(!asked[1].uri.contains("archive"), "the bucket this cluster holds is never asked of the far end: {}", asked[1].uri);
}

#[tokio::test]
async fn a_pull_into_a_cluster_that_keeps_no_versions_is_refused() {
    let app = AppState::new();
    let far = far_end();
    app.repl.set_instance_transport(far);
    let mut job = pull_job();
    let request = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };

    let error = job.ensure_valid(&app.repl, &Ctx::background(), &request, &*store()).await.err().expect("this cluster keeps no versions of what the source holds");
    let problem = error.downcast_ref::<BatchReplicationJobError>().expect("a batch job error naming the code the submitter sees");
    assert_eq!(problem.code, "InvalidBucketState", "a versioned source may not be pulled where no version is kept: {:?}", problem.description);
    assert!(problem.description.contains("photos") && problem.description.contains("archive"), "the description names both buckets: {:?}", problem.description);
}

#[tokio::test]
async fn a_source_key_too_short_to_sign_with_is_refused() {
    let mut job = pull_job();
    job.source.creds.access_key = "ab".to_string();
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "the key of the remote source is checked like any other credential: {error}");
}

#[tokio::test]
async fn a_target_secret_too_short_to_sign_with_is_refused() {
    let mut job = push_job();
    job.target.creds.secret_key = "abc".to_string();
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a secret below the minimum length is no credential at all: {error}");
}

#[tokio::test]
async fn a_push_job_cannot_hand_credentials_for_its_local_source() {
    let mut job = push_job();
    job.source.creds = creds("AKSOURCEKEY");
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a source this cluster reads itself signs nothing: {error}");
}

#[tokio::test]
async fn a_source_lookup_style_the_job_does_not_understand_is_refused() {
    let mut job = pull_job();
    job.source.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    job.source.path = "sideways".to_string();
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "an S3 source has to say how its buckets are addressed: {error}");
}

#[tokio::test]
async fn a_job_must_name_the_bucket_it_copies_from() {
    let mut job = push_job();
    job.source.bucket = String::new();
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a job that does not say where it copies from copies nothing: {error}");
}

#[tokio::test]
async fn a_target_endpoint_whose_port_is_not_a_number_is_refused() {
    let mut job = push_job();
    job.target.endpoint = "https://target.example.com:not-a-port".to_string();
    let error = refused(&mut job).await;
    assert!(error.to_string().contains("invalid port"), "no client is built for an endpoint whose port is not a number: {error}");
}

#[tokio::test]
async fn a_target_of_a_kind_the_server_does_not_run_is_refused() {
    let mut job = push_job();
    job.target.type_ = BatchJobReplicateResourceType("ftp".to_string().into());
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a job may only copy to an s3.lite cluster or an S3 service: {error}");
}

#[tokio::test]
async fn a_replication_job_whose_progress_cannot_be_read_never_starts_a_run() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    app.repl.set_instance_transport(far_end());
    let store = store();
    let definition = push_job();
    let request = Arc::new(BatchJobRequest { id: "job-1".to_string(), replicate: Some(definition.clone()), ..Default::default() });
    let report = BatchJobInfo { job_id: request.id.clone(), job_type: request.type_().to_string(), ..Default::default() }.get_job_report_path().expect("a replication job keeps a progress report");
    store.bad_reads.lock().unwrap().insert(report);

    let error = definition.start(&Ctx::background(), store, request, app).await.expect_err("a run that cannot read the progress of its job does not start");
    assert!(error.to_string().contains("loading job progress"), "the job says which step of its start failed: {error}");
}

#[tokio::test]
async fn a_copy_whose_submitter_is_no_longer_an_account_of_this_cluster_copies_nothing() {
    // The account that submitted the job was deleted before the run reached the version: the node cannot say who the
    // job acts as, so it neither pushes nor pulls.
    let submitted_with = account();
    let bound_in = state_with_policies(TestIam::holding("worker-key", UserIdentity { credentials: submitted_with.clone(), ..Default::default() }), Arc::new(TestBatchPolicies::default()));
    let submitter = new_batch_job_submitter_with(&AuthCtx::of(bound_in), &submitted_with).expect("a submitted job records the credential that submitted it");
    let app = state_with_policies(TestIam::empty_and_ready(), Arc::new(TestBatchPolicies::default()));
    let far = far_end();
    app.repl.set_instance_transport(far.clone());
    let store = store();
    let definition = push_job();
    let core = definition.connect(RemoteEndpoint::of_target(&definition.target), &app.repl, "job-1").expect("a client for the target of the job");
    let ctx = Ctx::background();
    let env = ReplicationEnv { ctx: &ctx, api: &*store, core: &core, actor: BatchActor { app, sub: &submitter } };
    let source = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), ..Default::default() };

    let error = definition.replicate_to_target(&env, &source, false).await.expect_err("a push whose submitter is gone is not a copy");
    assert!(is_batch_job_authz_error(&error), "the job ends with its own reason, not with a transport failure: {error}");
    let error = definition.replicate_from_source(&env, &source).await.expect_err("a pull whose submitter is gone is not a copy");
    assert!(is_batch_job_authz_error(&error), "the pull asks the same question first: {error}");
    assert!(far.requests().is_empty(), "the far end was never asked for the version: {:?}", far.requests());
    assert!(store.copies.lock().unwrap().is_empty(), "nothing was written here");
}

#[tokio::test]
async fn a_delete_the_submitter_may_not_read_is_never_sent_to_the_target() {
    let app = state_with_policies(TestIam::holding("worker-key", UserIdentity { credentials: account(), ..Default::default() }), Arc::new(TestBatchPolicies { mapped: Some(policy::Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{"Effect":"Deny","Action":["s3:*"],"Resource":["*"]}]}"#).expect("a policy that allows nothing")), ..Default::default() }));
    let far = far_end();
    app.repl.set_instance_transport(far.clone());
    let store = store();
    let definition = push_job();
    let core = definition.connect(RemoteEndpoint::of_target(&definition.target), &app.repl, "job-1").expect("a client for the target of the job");
    let submitter = new_batch_job_submitter_with(&AuthCtx::of(app), &account()).expect("a submitted job records its credential");
    let ctx = Ctx::background();
    let env = ReplicationEnv { ctx: &ctx, api: &*store, core: &core, actor: BatchActor { app, sub: &submitter } };
    let marker = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), delete_marker: true, ..Default::default() };

    let error = definition.replicate_to_target(&env, &marker, false).await.expect_err("the delete of a version the submitter may not read is refused");
    assert!(is_batch_job_authz_error(&error), "a denial of the submitter is a decision about the job: {error}");
    assert!(far.requests().is_empty(), "the target is never asked to remove what the submitter may not read: {:?}", far.requests());
}
