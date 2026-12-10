use super::*;

#[tokio::test]
async fn the_retry_loop_ticks_and_ends_with_the_pool() {
    let pool = Arc::new(pool());
    let running = {
        let pool = pool.clone();
        tokio::spawn(async move { pool.retry_loop().await; })
    };
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    pool.ctx.cancel();
    running.await.expect("the retry loop ends when the pool is cancelled");
}

#[tokio::test]
async fn a_paused_job_whose_state_cannot_be_saved_is_still_an_outage() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let store = Arc::new(BatchObjects::default());
    let job = Arc::new(BatchJobRequest { id: "job-1".to_string(), expire: Some(crate::BatchJobExpire { bucket: "photos".to_string(), ..Default::default() }), ..Default::default() });
    let info = BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), ..Default::default() };
    let path = info.get_job_report_path().expect("an expire job writes an expire report");
    store.bad_writes.lock().unwrap().insert(path);

    let outage = batch_unavailable("IAM is not initialized", Some(anyhow!("the store is not ready"))).expect("an outage");
    let progress = crate::BatchJobInfoRef::new(info);
    let error = progress.save_paused(app, BatchRun { ctx: &Ctx::background(), api: &*store, job: &job }, outage).await.expect_err("the outage is handed back to the scheduler");

    assert!(is_batch_job_unavailable(&error), "a job that could not be saved stays an outage, not a failure: {error}");
    assert!(error.to_string().starts_with("saving paused job: IAM is not initialized: the store is not ready"), "the outage is kept and the failed save is joined onto it: {error}");
    assert!(error.to_string().contains("metadata write failed"), "the reason the state could not be written is part of the answer: {error}");
    assert_eq!(progress.read().paused_reason, "IAM is not initialized: the store is not ready", "the in-memory state is paused even though it was not written");
}

// --- the fence of a record that no longer holds a request ---

#[test]
fn a_terminated_record_fences_a_second_request_for_the_same_job() {
    let pool = pool();
    let first = request("job-1");
    admit(&pool, &first, "running");
    pool.finish_job(&first, None);

    let owners = pool.jmu.lock();
    assert_eq!(owners.job_owners["job-1"].state, "terminal", "the startup scan has not returned, so the record stays");
    assert!(owners.job_owners["job-1"].req.is_none(), "the record holds no request any more: it is a fence, not a job");
    drop(owners);

    let again = request("job-1");
    assert!(!pool.begin_job(&again), "a request that was never queued cannot restart the job the fence holds");

    pool.finish_job(&again, None);
    assert_eq!(pool.jmu.lock().job_owners["job-1"].state, "terminal", "the refused request does not replace the fence it was refused by");
}

#[test]
fn a_queued_job_that_never_started_cannot_be_finished() {
    let pool = pool();
    let job = request("job-1");
    admit(&pool, &job, "queued");

    pool.finish_job(&job, None);

    let owners = pool.jmu.lock();
    assert_eq!(owners.job_owners["job-1"].state, "queued", "only a running job can finish: this one still waits for its worker");
    assert!(owners.job_owners["job-1"].req.is_some(), "the queued request still owns the job");
}

#[tokio::test]
async fn a_submitter_whose_policy_allows_starting_jobs_starts_one() {
    let cred = account("worker-key", "worker-secret");
    let app = state_holding("worker-key", UserIdentity { credentials: cred.clone(), ..Default::default() }, Some(policy_of(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["admin:StartBatchJob"]}]}"#)));

    authorize_batch_start(app, &Ctx::background(), &start_head(), &cred, false).await.expect("the policy mapped onto the submitter allows the start");
}

#[tokio::test]
async fn a_submitter_with_nothing_allowing_it_cannot_start_a_job() {
    let cred = account("worker-key", "worker-secret");
    let app = state_holding("worker-key", UserIdentity { credentials: cred.clone(), ..Default::default() }, None);

    let error = authorize_batch_start(app, &Ctx::background(), &start_head(), &cred, false).await.expect_err("no policy of this account allows it to start a batch job");
    assert!(is_batch_job_authz_error(&error), "a missing allowance is a decision, not a failure: {error}");
    assert_eq!(error.to_string(), "the batch job submitter is not allowed admin:StartBatchJob", "the refusal names the action the job was refused");
}

#[tokio::test]
async fn an_explicit_deny_refuses_the_start_next_to_an_allow() {
    let cred = account("worker-key", "worker-secret");
    let app = state_holding(
        "worker-key",
        UserIdentity { credentials: cred.clone(), ..Default::default() },
        Some(policy_of(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["admin:StartBatchJob"]},{"Effect":"Deny","Action":["admin:StartBatchJob"]}]}"#)),
    );

    let error = authorize_batch_start(app, &Ctx::background(), &start_head(), &cred, false).await.expect_err("an explicit Deny wins over the Allow in the same policy");
    assert!(is_batch_job_authz_error(&error), "the account was told no: {error}");
}

#[tokio::test]
async fn the_account_itself_starts_a_job_without_any_policy() {
    let app = state_holding("unused", UserIdentity { credentials: account("unused", "unused-secret"), ..Default::default() }, None);
    let root = auth::Credentials { access_key: ROOT_KEY.to_string(), secret_key: ROOT_SECRET.to_string(), ..Default::default() };

    authorize_batch_start(app, &Ctx::background(), &start_head(), &root, true).await.expect("the owner of the account needs no mapped policy to start a job");
}

#[tokio::test]
async fn no_job_is_started_while_the_identity_store_is_still_loading() {
    let cred = account("worker-key", "worker-secret");
    let app = state_with_batch_authz(store_holding("worker-key", UserIdentity { credentials: cred.clone(), ..Default::default() }, false, false), TestBatchPolicies::default());

    let error = authorize_batch_start(app, &Ctx::background(), &start_head(), &cred, false).await.expect_err("IAM is not answering for the submitter");
    assert!(is_batch_job_unavailable(&error), "a store that has not loaded is an outage, not a denial: {error}");
    assert!(!is_batch_job_authz_error(&error), "nothing has been decided about this credential");
}

#[tokio::test]
async fn a_submitter_the_store_cannot_reach_waits_for_a_later_start() {
    let cred = account("worker-key", "worker-secret");
    let app = state_with_batch_authz(store_holding("worker-key", UserIdentity { credentials: cred.clone(), ..Default::default() }, true, true), TestBatchPolicies::default());

    let error = authorize_batch_start(app, &Ctx::background(), &start_head(), &cred, false).await.expect_err("the store is not answering");
    assert!(is_batch_job_unavailable(&error), "the request is retried while the store is down: {error}");
    assert!(error.to_string().contains("the identity store is not reachable"), "the outage of the store is the reason given: {error}");
}

#[tokio::test]
async fn a_batch_job_is_refused_before_the_server_has_an_object_layer() {
    let app = state_with_batch_authz(TestIam::empty_and_ready(), TestBatchPolicies::default());

    let answer = refused(validate_batch_job_admin_req(app, &Ctx::background(), &start_head()).await, "nothing can run a job yet");
    assert_eq!(answer.code, "XS3liteServerNotInitialized", "the server says what is missing rather than pretending the caller is wrong");
    assert_eq!(answer.http_status_code, http_status(::http::StatusCode::SERVICE_UNAVAILABLE));
}

#[tokio::test]
async fn a_batch_job_is_refused_while_the_cluster_hub_is_missing() {
    let app = state_ready_to_start(store_with(false, &[]), TestIam::empty_and_ready(), TestBatchPolicies::default());
    app.notify.notification_sys.svc_set(None);

    let answer = refused(validate_batch_job_admin_req(app, &Ctx::background(), &start_head()).await, "a job reports its progress through the hub, so it cannot start without one");
    assert_eq!(answer.code, "XS3liteServerNotInitialized");
}

#[tokio::test]
async fn a_batch_job_is_refused_while_the_identity_store_is_still_loading() {
    let app = state_ready_to_start(store_with(false, &[]), TestIam::empty_and_ready(), TestBatchPolicies::default());
    app.iam.iam_sys.svc_set(Some(Arc::new(TestIam { decisions_ready: false, ..Default::default() })));

    let answer = refused(validate_batch_job_admin_req(app, &Ctx::background(), &start_head()).await, "no decision about a submitter is possible yet");
    assert_eq!(answer.code, "XS3liteServerNotInitialized", "the same answer as for any other missing dependency");
}

#[tokio::test]
async fn an_unsigned_request_to_start_a_batch_job_is_answered_access_denied() {
    let app = state_ready_to_start(store_with(false, &[]), TestIam::empty_and_ready(), TestBatchPolicies::default());

    let answer = refused(validate_batch_job_admin_req(app, &Ctx::background(), &start_head()).await, "an anonymous request cannot start a job");
    assert_eq!(answer.code, "AccessDenied");
}

#[tokio::test]
async fn a_signed_request_starts_a_job_as_its_caller_and_hands_over_the_object_layer() {
    let cred = account("worker-key", "worker-secret");
    let app = state_ready_to_start(
        store_with(false, &["photos"]),
        TestIam::holding("worker-key", UserIdentity { credentials: cred, ..Default::default() }),
        TestBatchPolicies { mapped: Some(policy_of(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["admin:StartBatchJob"]}]}"#)), ..Default::default() },
    );

    let Ok((api, authenticated)) = validate_batch_job_admin_req(app, &Ctx::background(), &signed_start_head("worker-key", "worker-secret")).await else { panic!("the signature and the policy of the caller both hold") };
    assert_eq!(authenticated.access_key, "worker-key", "the job runs as the credential that signed the request");
    api.get_bucket_info(&Ctx::background(), "photos", BucketOptions::default()).await.expect("the handler works on the object layer of this server");
    assert!(api.get_bucket_info(&Ctx::background(), "absent", BucketOptions::default()).await.is_err(), "and it is that layer that knows which buckets exist");
}

#[tokio::test]
async fn a_signed_caller_without_the_right_to_start_a_job_is_answered_access_denied() {
    let cred = account("worker-key", "worker-secret");
    let app = state_ready_to_start(store_with(false, &[]), TestIam::holding("worker-key", UserIdentity { credentials: cred, ..Default::default() }), TestBatchPolicies::default());

    let answer = refused(validate_batch_job_admin_req(app, &Ctx::background(), &signed_start_head("worker-key", "worker-secret")).await, "the policy of the caller does not allow the start");
    assert_eq!(answer.code, "AccessDenied", "a decision is final: the client is not asked to retry");
    assert!(answer.description.contains("admin:StartBatchJob"), "the refusal says what the caller may not do: {}", answer.description);
}

#[tokio::test]
async fn a_policy_the_store_cannot_answer_with_is_answered_service_unavailable() {
    let cred = account("worker-key", "worker-secret");
    let app = state_ready_to_start(
        store_with(false, &[]),
        TestIam::holding("worker-key", UserIdentity { credentials: cred, ..Default::default() }),
        TestBatchPolicies { failure: Some("the policy store is not reachable".to_string()), ..Default::default() },
    );

    let answer = refused(validate_batch_job_admin_req(app, &Ctx::background(), &signed_start_head("worker-key", "worker-secret")).await, "nothing was decided about this caller");
    assert_eq!(answer.code, "ServiceUnavailable", "an outage is not turned into a denial: {}", answer.description);
    assert_eq!(answer.http_status_code, http_status(::http::StatusCode::SERVICE_UNAVAILABLE));
    assert!(answer.description.contains("the policy store is not reachable"), "the caller is told what broke: {}", answer.description);
}

#[test]
fn an_outage_on_a_request_the_submitter_already_cancelled_ends_the_job() {
    let pool = pool();
    let job = request("job-1");
    admit(&pool, &job, "running");
    job.ctx.cancel();

    let outage = batch_unavailable("IAM is not initialized", Some(anyhow!("the store is not ready"))).expect("an outage");
    pool.finish_job(&job, Some(&outage));

    assert_eq!(pool.jmu.lock().job_owners["job-1"].state, "terminal", "an outage cannot schedule another attempt of a request that is already gone");
}

#[test]
fn the_tick_queues_a_paused_job_with_no_wait_of_its_own_and_skips_the_running_one() {
    let pool = pool();
    let running = request("job-1");
    let paused = request("job-2");
    admit(&pool, &running, "running");
    admit(&pool, &paused, "paused");

    pool.retry_due(Instant::now());

    let owners = pool.jmu.lock();
    assert_eq!(owners.job_owners["job-1"].state, "running", "a job that is already running is not handed to a worker again");
    assert_eq!(owners.job_owners["job-2"].state, "queued", "a pause that records no wait of its own is due at once");
}
