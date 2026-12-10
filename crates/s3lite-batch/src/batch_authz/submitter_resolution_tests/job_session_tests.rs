use super::*;

#[tokio::test]
async fn an_owner_job_is_refused_while_root_access_is_turned_off() {
    let cred = account("worker-key", "secret", ROOT_KEY);
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);
    app.cells.cfg.api_config.mu.write().root_access = false;

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_INVALID).to_string(), "a job that would act as the account is refused while the account itself is disabled");
}

#[tokio::test]
async fn a_temporary_credential_carries_the_claims_of_its_session_token() {
    let cred = temp_account(&signed_session_token(r#"{"accessKey":"session-key","exp":4000000000,"policy":"inherited"}"#, "temp-secret"));
    let app = state_holding("session-key", record(&cred));
    let submitter = bound(app, &cred);
    assert_eq!(submitter.type_, BATCH_SUBMITTER_TEMPORARY);

    let principal = resolve(app, submitter).await.expect("the token of the session still verifies");
    assert!(principal.temp, "a session token that expires is a temporary credential");
    assert_eq!(principal.typ, BATCH_SUBMITTER_TEMPORARY);
    assert_eq!(principal.claims.get("policy").and_then(serde_json::Value::as_str), Some("inherited"), "the claims of the token are evaluated with the job");
    assert!(principal.owner, "a session of the root account acts with the authority of the account");
}

#[tokio::test]
async fn a_session_policy_claim_takes_the_job_out_of_the_root_account() {
    let narrowed = base64::engine::general_purpose::STANDARD.encode(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#);
    let cred = temp_account(&signed_session_token(&format!(r#"{{"accessKey":"session-key","exp":4000000000,"{policy}":"{narrowed}"}}"#, policy = policy::SESSION_POLICY_NAME), "temp-secret"));
    let app = state_holding("session-key", record(&cred));
    let submitter = bound(app, &cred);

    let principal = resolve(app, submitter).await.expect("a session policy narrows the job, it does not invalidate it");
    assert!(principal.claims.contains_key(policy::SESSION_POLICY_NAME), "the claim itself is kept for the policy evaluator");
    assert!(principal.claims.contains_key(&*crate::SESSION_POLICY_NAME_EXTRACTED), "and the decoded document is what the job evaluates");
    assert!(!principal.owner, "a job narrowed by a session policy is not the account acting");
}

#[tokio::test]
async fn a_site_signing_key_that_cannot_be_read_leaves_the_job_for_a_later_start() {
    let cred = temp_account("not-a-session-token");
    let app = state_holding("session-key", record(&cred));
    app.repl.site_replication_sys.svc_set(Some(Arc::new(SiteWithoutKey)));
    let submitter = bound(app, &cred);

    let error = refusal_of(app, Some(submitter)).await;
    assert!(is_batch_job_unavailable(&error), "a signing key the site cannot hand over is an outage, not a credential that stopped being valid: {error}");
    assert!(reason(&error).contains("token signing key"), "the job names the dependency it could not read: {error}");
}

#[tokio::test]
async fn a_session_token_that_cannot_be_verified_ends_the_job() {
    let cred = temp_account("not-a-session-token");
    let app = state_holding("session-key", record(&cred));
    let submitter = bound(app, &cred);

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_INVALID).to_string(), "a token no signing key of this deployment issued cannot authorize a job");
}

#[tokio::test]
async fn every_request_of_the_job_is_authorized_as_its_submitter() {
    let cred = account("worker-key", "secret", "worker-key");
    let allow = policy::Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#).expect("a valid policy document");
    let app = state_with_batch_authz(TestIam::holding("worker-key", record(&cred)), TestBatchPolicies { mapped: Some(allow), ..Default::default() });
    let submitter = bound(app, &cred);
    let requests = [
        BatchAuthzRequest { action: policy::GET_OBJECT_ACTION, bucket: "photos".to_string(), object: "a.jpg".to_string(), ..Default::default() },
        BatchAuthzRequest { action: policy::GET_OBJECT_ACTION, bucket: "photos".to_string(), object: "b.jpg".to_string(), ..Default::default() },
    ];

    Some(submitter).authorize(AuthCtx::of(app), &Ctx::background(), &requests).await.expect("the policy of the submitter allows both objects");
}

#[tokio::test]
async fn a_request_the_submitter_is_not_allowed_refuses_the_whole_job() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);
    let requests = [BatchAuthzRequest { action: policy::DELETE_OBJECT_ACTION, bucket: "photos".to_string(), object: "a.jpg".to_string(), ..Default::default() }];

    let error = Some(submitter).authorize(AuthCtx::of(app), &Ctx::background(), &requests).await.unwrap_err();
    assert!(is_batch_job_authz_error(&error), "a refusal of the submitter is a decision about the job");
    assert_eq!(reason(&error), "the batch job submitter is not allowed s3:DeleteObject on photos/a.jpg");
}

#[tokio::test]
async fn the_pointer_shapes_of_a_submitter_resolve_the_same_principal() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);
    let auth = AuthCtx::of(app);
    let ctx = Ctx::background();

    assert_eq!(submitter.principal(auth.clone(), &ctx).await.unwrap().access_key, "worker-key", "the value held by the job record");
    let shared = Arc::new(submitter.clone());
    assert_eq!(shared.principal(auth.clone(), &ctx).await.unwrap().access_key, "worker-key", "the same record behind a shared pointer");
    assert_eq!(Some(shared).principal(auth.clone(), &ctx).await.unwrap().access_key, "worker-key", "an optional shared pointer");
    let missing: Option<Arc<BatchJobSubmitter>> = None;
    let error = match missing.principal(auth, &ctx).await {
        Ok(_) => panic!("a nil pointer cannot resolve a principal"),
        Err(error) => error,
    };
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_RESUBMIT).to_string(), "a nil pointer is the same job without a submitter");
}

#[tokio::test]
async fn every_pointer_shape_authorizes_the_requests_of_the_job() {
    let cred = account("worker-key", "secret", "worker-key");
    let allow = policy::Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#).expect("a valid policy document");
    let app = state_with_batch_authz(TestIam::holding("worker-key", record(&cred)), TestBatchPolicies { mapped: Some(allow), ..Default::default() });
    let submitter = bound(app, &cred);
    let auth = AuthCtx::of(app);
    let ctx = Ctx::background();
    let requests = [BatchAuthzRequest { action: policy::GET_OBJECT_ACTION, bucket: "photos".to_string(), object: "a.jpg".to_string(), ..Default::default() }];

    submitter.authorize(auth.clone(), &ctx, &requests).await.expect("the job record that holds the submitter by value");
    let shared = Arc::new(submitter.clone());
    shared.authorize(auth.clone(), &ctx, &requests).await.expect("the same record behind a shared pointer");
    Some(shared).authorize(auth.clone(), &ctx, &requests).await.expect("an optional shared pointer");
    let missing: Option<Arc<BatchJobSubmitter>> = None;
    let error = missing.authorize(auth, &ctx, &requests).await.unwrap_err();
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_RESUBMIT).to_string(), "a nil pointer authorizes nothing, as the job that records no submitter");
}

#[tokio::test]
async fn a_root_account_replaced_by_another_access_key_ends_the_root_job() {
    let app = state_holding("unused", record(&account("unused", "unused-secret", "unused")));
    let submitter = bound(app, &auth::Credentials { access_key: ROOT_KEY.to_string(), secret_key: ROOT_SECRET.to_string(), ..Default::default() });
    // The account was removed and a different key is now the root of this deployment.
    app.iam.active_cred.write().access_key = "a-different-root-key".to_string();

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_CHANGED).to_string(), "the record the job was bound to is no longer the root credential at all");
}

#[tokio::test]
async fn a_credential_that_changed_its_kind_is_not_the_submitter() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);
    assert_eq!(submitter.type_, BATCH_SUBMITTER_USER, "a plain account key is bound as a user");

    // The same access key now names a session credential: a different kind of authority.
    let now_temporary = auth::Credentials { session_token: "a-reissued-session-token".to_string(), expiration: Timestamp::from_secs_nanos(4_000_000_000, 0), ..cred.clone() };
    let app = state_holding("worker-key", record(&now_temporary));

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_CHANGED).to_string(), "the job was submitted as an account key, not as a session");
}

#[tokio::test]
async fn a_credential_moved_under_another_parent_is_not_the_submitter() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);

    // The same key and secret, now owned by a different account: the kind is unchanged, the authority is not.
    let moved = auth::Credentials { parent_user: "another-account".to_string(), ..cred.clone() };
    let app = state_holding("worker-key", record(&moved));

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_CHANGED).to_string(), "a credential that answers to another account is not the one that submitted the job");
}

// The session policy claim of a token that is not text at all: the JWT layer reads only text claims, so it lets a
// number through, and the job is the place where it turns into a refusal.
#[tokio::test]
async fn a_session_policy_claim_that_is_not_text_ends_the_job() {
    let cred = temp_account(&signed_session_token(&format!(r#"{{"accessKey":"session-key","exp":4000000000,"{policy}":42}}"#, policy = policy::SESSION_POLICY_NAME), "temp-secret"));
    let app = state_holding("session-key", record(&cred));
    let submitter = bound(app, &cred);

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_INVALID).to_string(), "a session policy that is not text is not a policy the job may run under");
    assert!(!is_batch_job_unavailable(&error), "a claim of the wrong type is a decision, not a temporary failure");
}

#[tokio::test]
async fn a_session_policy_that_cannot_be_decoded_ends_the_job() {
    let cred = temp_account(&signed_session_token(&format!(r#"{{"accessKey":"session-key","exp":4000000000,"{policy}":"not base64 at all!"}}"#, policy = policy::SESSION_POLICY_NAME), "temp-secret"));
    let app = state_holding("session-key", record(&cred));
    let submitter = bound(app, &cred);

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_INVALID).to_string(), "a session whose policy the server cannot read is not a policy the job may run under");
}
