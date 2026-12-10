use super::*;

#[test]
fn a_deny_that_needs_the_request_context_refuses_the_action() {
    let (kept, dropped, refuses) = batch_context_free(Some(policy_of_statements(&[DENY_NEEDING_PREFIX])), &object_args(), &HashMap::new());
    assert!(refuses && !dropped, "skipping a Deny that may apply would allow what a request could not");
    assert_eq!(kept.expect("the policy itself is returned untouched").statements.len(), 1);
}

#[test]
fn a_policy_that_depends_on_the_request_refuses_the_action_of_the_job() {
    let request = BatchAuthzRequest { action: policy::GET_OBJECT_ACTION, bucket: "photos".to_string(), object: "a.jpg".to_string(), ..Default::default() };
    let denied = BatchJobAuthzError { reason: batch_denied_reason(&request) };

    let error = drop_context_dependent_statements(Some(policy_of_statements(&[DENY_NEEDING_PREFIX])), None, &object_args(), &request, &denied).unwrap_err().to_string();
    assert_eq!(error, "the batch job submitter is not allowed s3:GetObject on photos/a.jpg: a policy statement depends on request context that a batch job does not have");
}

#[test]
fn a_session_policy_loses_the_allow_the_job_cannot_answer() {
    let request = BatchAuthzRequest { action: policy::GET_OBJECT_ACTION, bucket: "photos".to_string(), object: "a.jpg".to_string(), ..Default::default() };
    let denied = BatchJobAuthzError { reason: batch_denied_reason(&request) };

    let (mapped, session, narrowed) = drop_context_dependent_statements(Some(policy_of_statements(&[PLAIN_ALLOW])), Some(policy_of_statements(&[NEEDING_PREFIX])), &object_args(), &request, &denied).expect("the statements are dropped, not evaluated");
    assert!(narrowed, "the session policy lost an Allow, so it decides in its narrowed form");
    assert_eq!(mapped.expect("the mapped policy is untouched").statements.len(), 1);
    assert!(session.expect("the session policy keeps the rest").statements.is_empty());

    let (mapped, session, narrowed) = drop_context_dependent_statements(Some(policy_of_statements(&[NEEDING_PREFIX])), Some(policy_of_statements(&[PLAIN_ALLOW])), &object_args(), &request, &denied).expect("a dropped Allow narrows only the policy that holds it");
    assert!(!narrowed, "the session policy had nothing to drop, so it decides as written");
    assert!(mapped.expect("the mapped policy keeps the rest").statements.is_empty(), "the Allow the job cannot answer is gone from the mapped policy");
    assert_eq!(session.expect("the session policy is untouched").statements.len(), 1);
    assert_eq!(drop_context_dependent_statements(Some(policy_of_statements(&[DENY_NEEDING_PREFIX])), Some(policy_of_statements(&[NEEDING_PREFIX])), &object_args(), &request, &denied).unwrap_err().to_string(), "the batch job submitter is not allowed s3:GetObject on photos/a.jpg: a policy statement depends on request context that a batch job does not have", "a mapped Deny refuses the action before the session policy is read");
}

#[test]
fn a_refusal_is_recognised_under_the_context_it_was_wrapped_in() {
    let refusal: Error = BatchJobAuthzError { reason: "the submitter is not allowed".to_string() }.into();
    assert!(is_batch_job_authz_error(&refusal));
    assert!(is_batch_job_authz_error(&refusal.context("the batch job could not start")), "the job reads its own refusal through the context of the run");
    assert!(!is_batch_job_authz_error(&anyhow!("the meta volume is not writable")), "an outage is not a decision");
}

#[test]
fn a_condition_value_that_is_not_text_cannot_be_answered_by_the_job() {
    let nothing = HashMap::new();
    assert!(batch_condition_value_needs_variables("StringEquals", &condition::Value::Int(7), &nothing), "a number is not a value the job could fill");
    assert!(!batch_condition_value_needs_variables("StringEquals", &condition::new_string_value("test"), &nothing));
    assert!(batch_condition_value_needs_variables("StringEquals", &condition::new_string_value("${aws:username}"), &nothing));
    assert!(!batch_condition_value_needs_variables("StringEquals", &condition::new_string_value("${aws:username}"), &supplied_keys(&["aws:username"])));

    let encoded = base64::engine::general_purpose::STANDARD.encode("${aws:username}");
    assert!(batch_condition_value_needs_variables("BinaryEquals", &condition::new_string_value(&encoded), &nothing), "BinaryEquals is decoded before its variables are looked for");
    assert!(batch_condition_value_needs_variables("BinaryEquals", &condition::new_string_value("not base64 @@!"), &nothing), "a value the evaluator cannot decode is not one the job can answer");
}

#[test]
fn the_root_credential_is_bound_to_the_job_that_authenticated_with_it() {
    let app = AppState::new();
    {
        let mut root = app.iam.active_cred.write();
        root.access_key = "root-access".to_string();
        root.secret_key = "root-secret".to_string();
    }
    let auth = AuthCtx::of(&app);
    let root = auth::Credentials { access_key: "root-access".to_string(), secret_key: "root-secret".to_string(), ..Default::default() };

    let submitter = new_batch_job_submitter_with(&auth, &root).expect("the credential that authenticated the request");
    assert_eq!(submitter.type_, BATCH_SUBMITTER_ROOT);
    assert_eq!(submitter.version, BATCH_JOB_SUBMITTER_VERSION);
    assert_eq!(submitter.access_key, "root-access");
    assert!(submitter.parent_user.is_empty(), "the root credential has no parent");
    assert_eq!(submitter.binding, batch_submitter_binding(BATCH_SUBMITTER_ROOT, &app.iam.active_cred.read()));

    let other_secret = auth::Credentials { secret_key: "someone-elses-secret".to_string(), ..root.clone() };
    assert_eq!(new_batch_job_submitter_with(&auth, &other_secret).err().map(|e| e.to_string()).expect("another secret behind the same access key is refused"), ERR_BATCH_JOB_CHANGED.to_string(), "the same access key with another secret is not the root");

    let anonymous = auth::Credentials { access_key: String::new(), ..Default::default() };
    assert_eq!(new_batch_job_submitter_with(&auth, &anonymous).err().map(|e| e.to_string()).expect("a request with no credential is refused"), ERR_BATCH_JOB_INVALID.to_string(), "a request that authenticated with no credential submits nothing");
}

#[test]
fn an_identity_store_that_has_not_loaded_cannot_answer_for_the_submitter() {
    let app = state_with_batch_authz(TestIam::not_initialized(), TestBatchPolicies::default());
    app.iam.active_cred.write().access_key = "root-access".to_string();
    let worker = auth::Credentials { access_key: "worker-key".to_string(), secret_key: "secret".to_string(), parent_user: "worker-key".to_string(), ..Default::default() };

    let error = new_batch_job_submitter_with(&AuthCtx::of(app), &worker).err().expect("a submitter the store cannot vouch for submits nothing");
    assert!(is_batch_job_unavailable(&error), "a store that cannot answer the lookup is an outage, not a decision: {error}");
    assert!(!is_batch_job_authz_error(&error), "nothing was decided about the submitter, so the job is not refused");
    assert!(error.to_string().contains("IAM identity lookup"), "the job names the lookup that failed: {error}");
}

#[test]
fn the_record_behind_the_access_key_must_be_the_credential_that_authenticated() {
    let cred = auth::Credentials { access_key: "worker-key".to_string(), secret_key: "secret".to_string(), parent_user: "worker-key".to_string(), session_token: "token".to_string(), ..Default::default() };
    let submit = |identity: UserIdentity| {
        let app = state_with_batch_authz(TestIam::holding("worker-key", identity), TestBatchPolicies::default());
        app.iam.active_cred.write().access_key = "root-access".to_string();
        new_batch_job_submitter_with(&AuthCtx::of(app), &cred)
    };

    let error = submit(UserIdentity { credentials: cred.clone(), deleted: true, ..Default::default() }).err().expect("a removed account submits nothing");
    assert_eq!(error.to_string(), ERR_BATCH_JOB_CHANGED.to_string(), "a removed account is not the submitter any more, even while its key is still readable");

    for changed in [
        auth::Credentials { parent_user: "another-parent".to_string(), ..cred.clone() },
        auth::Credentials { secret_key: "another-secret".to_string(), ..cred.clone() },
        auth::Credentials { session_token: "another-token".to_string(), ..cred.clone() },
    ] {
        let error = submit(UserIdentity { credentials: changed, ..Default::default() }).err().expect("another credential behind that key submits nothing");
        assert_eq!(error.to_string(), ERR_BATCH_JOB_CHANGED.to_string(), "the store holds another credential than the one that signed the request");
    }

    let submitter = submit(UserIdentity { credentials: cred.clone(), updated_at: Timestamp::from_secs_nanos(3_000_000_000, 0), revoked_before: Timestamp::from_secs_nanos(2_000_000_000, 0), ..Default::default() })
        .expect("the record of the credential that signed the request submits the job");
    assert_eq!(submitter.access_key, "worker-key");
    assert_eq!(submitter.parent_user, "worker-key", "the parent comes from the record, not from the request");
    assert_eq!(submitter.updated_at, Timestamp::from_secs_nanos(3_000_000_000, 0), "the job keeps when the account was last changed");
    assert_eq!(submitter.revoked_before, Timestamp::from_secs_nanos(2_000_000_000, 0), "and when its sessions were revoked");
    assert_eq!(submitter.binding, batch_submitter_binding(BATCH_SUBMITTER_USER, &cred), "the fingerprint is keyed with the secret of the stored record");
}

#[test]
fn a_session_policy_statement_that_needs_the_request_refuses_the_action_as_a_mapped_one_does() {
    let request = BatchAuthzRequest { action: policy::GET_OBJECT_ACTION, bucket: "photos".to_string(), object: "a.jpg".to_string(), ..Default::default() };
    let denied = BatchJobAuthzError { reason: batch_denied_reason(&request) };

    let error = drop_context_dependent_statements(Some(policy_of_statements(&[PLAIN_ALLOW])), Some(policy_of_statements(&[DENY_NEEDING_PREFIX])), &object_args(), &request, &denied)
        .unwrap_err()
        .to_string();
    assert_eq!(error, "the batch job submitter is not allowed s3:GetObject on photos/a.jpg: a policy statement depends on request context that a batch job does not have", "the mapped policy answers on its own, so the refusal comes from the session policy");
}

#[test]
fn every_allow_the_job_cannot_answer_is_dropped_and_not_only_the_first() {
    let (kept, dropped, refuses) = batch_context_free(Some(policy_of_statements(&[NEEDING_PREFIX, NEEDING_PREFIX_OTHER, PLAIN_ALLOW])), &object_args(), &HashMap::new());
    assert!(dropped && !refuses);
    let kept = kept.expect("the narrowed policy");
    assert_eq!(kept.statements.len(), 1, "both Allows that need the listing prefix are gone, the plain one stays");
    assert!(kept.statements[0].conditions.is_empty(), "the statement that stays is the one without conditions");
}
