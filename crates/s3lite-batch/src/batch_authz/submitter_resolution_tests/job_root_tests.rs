use super::*;

#[tokio::test]
async fn a_job_recorded_by_another_submitter_version_is_not_resolved() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let mut submitter = bound(app, &cred);
    submitter.version = BATCH_JOB_SUBMITTER_VERSION + 1;

    let error = refusal_of(app, Some(submitter)).await;
    assert!(reason(&error).contains("unsupported batch job submitter version 2"), "the job says which version it was written by: {error}");
    assert!(!is_batch_job_unavailable(&error), "a version we cannot read is a decision, not a temporary failure");
}

#[tokio::test]
async fn a_job_that_records_no_submitter_is_refused() {
    let app = state_holding("worker-key", record(&account("worker-key", "secret", "worker-key")));

    let error = refusal_of(app, None::<BatchJobSubmitter>).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_RESUBMIT).to_string(), "a job queued by an earlier release is never authorized");

    // The same for a record that names no account: it says nothing about who submitted the job.
    let anonymous = BatchJobSubmitter { version: BATCH_JOB_SUBMITTER_VERSION, type_: BATCH_SUBMITTER_USER.to_string(), ..Default::default() };
    assert_eq!(reason(&refusal_of(app, Some(anonymous)).await), (*ERR_BATCH_JOB_RESUBMIT).to_string());
}

#[tokio::test]
async fn nothing_is_decided_while_the_identity_store_is_loading() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_with_batch_authz(TestIam::default(), TestBatchPolicies::default());
    let mut root = app.iam.active_cred.write();
    root.access_key = ROOT_KEY.to_string();
    root.secret_key = ROOT_SECRET.to_string();
    drop(root);
    let submitter = BatchJobSubmitter { version: BATCH_JOB_SUBMITTER_VERSION, type_: BATCH_SUBMITTER_USER.to_string(), access_key: cred.access_key.clone(), parent_user: cred.parent_user.clone(), binding: batch_submitter_binding(BATCH_SUBMITTER_USER, &cred), ..Default::default() };

    let error = refusal_of(app, Some(submitter)).await;
    assert!(is_batch_job_unavailable(&error), "a store that has not loaded cannot say whether the submitter still holds: {error}");
    assert!(!is_batch_job_authz_error(&error), "the store is not saying anything about the submitter: this is not a decision");
}

#[tokio::test]
async fn a_submitter_of_an_unknown_kind_has_to_submit_the_job_again() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let submitter = BatchJobSubmitter { type_: "instance-role".to_string(), binding: batch_submitter_binding("instance-role", &cred), ..bound(app, &cred) };

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_RESUBMIT).to_string(), "a kind of credential the resolver does not know is not guessed at");
}

#[tokio::test]
async fn the_root_credential_acts_as_the_root_owner_of_its_job() {
    let app = state_holding("unused", record(&account("unused", "unused-secret", "unused")));
    let root = auth::Credentials { access_key: ROOT_KEY.to_string(), secret_key: ROOT_SECRET.to_string(), ..Default::default() };
    let submitter = bound(app, &root);
    assert_eq!(submitter.type_, BATCH_SUBMITTER_ROOT, "the root credential is bound as itself");
    assert_eq!(submitter.parent_user, "", "root has no parent record");

    let principal = resolve(app, submitter).await.expect("the root credential is still the one that submitted the job");
    assert_eq!(principal.typ, BATCH_SUBMITTER_ROOT);
    assert_eq!(principal.access_key, ROOT_KEY);
    assert!(principal.owner, "a root job runs with the authority of the account");
    assert!(!principal.temp && !principal.service);
}

#[tokio::test]
async fn a_root_job_is_refused_while_root_access_is_turned_off() {
    let app = state_holding("unused", record(&account("unused", "unused-secret", "unused")));
    let root = auth::Credentials { access_key: ROOT_KEY.to_string(), secret_key: ROOT_SECRET.to_string(), ..Default::default() };
    let submitter = bound(app, &root);
    app.cells.cfg.api_config.mu.write().root_access = false;

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_INVALID).to_string(), "a disabled root account cannot run a job even when the binding still matches");
}

#[tokio::test]
async fn a_rotated_root_secret_ends_the_root_job() {
    let app = state_holding("unused", record(&account("unused", "unused-secret", "unused")));
    let submitter = bound(app, &auth::Credentials { access_key: ROOT_KEY.to_string(), secret_key: ROOT_SECRET.to_string(), ..Default::default() });
    app.iam.active_cred.write().secret_key = "a-rotated-root-secret".to_string();

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_CHANGED).to_string(), "the job was submitted with the old root secret");
}

#[tokio::test]
async fn a_key_promoted_to_root_is_no_longer_the_submitter() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);
    app.iam.active_cred.write().access_key = cred.access_key.clone();

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_CHANGED).to_string(), "the same access key now names the root account, not the account that submitted the job");
}

#[tokio::test]
async fn a_deleted_credential_is_not_a_valid_submitter() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);
    let gone = UserIdentity { deleted: true, ..record(&cred) };
    let app = state_with_batch_authz(TestIam::holding("worker-key", gone), TestBatchPolicies::default());
    app.iam.active_cred.write().access_key = ROOT_KEY.to_string();

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_INVALID).to_string(), "a removed account cannot act any more, whatever its binding says");
}

#[tokio::test]
async fn an_identity_store_that_cannot_answer_leaves_the_job_for_a_later_start() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);
    let app = state_with_batch_authz(TestIam::unreachable(), TestBatchPolicies::default());
    app.iam.active_cred.write().access_key = ROOT_KEY.to_string();

    let error = refusal_of(app, Some(submitter)).await;
    assert!(is_batch_job_unavailable(&error), "an outage is not a revocation: {error}");
    assert!(!is_batch_job_authz_error(&error), "the store failure is reported as itself");
}

#[tokio::test]
async fn a_rotated_secret_is_not_the_credential_that_submitted_the_job() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);

    let rotated = auth::Credentials { secret_key: "a-rotated-secret".to_string(), ..cred.clone() };
    let app = state_holding("worker-key", record(&rotated));
    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_CHANGED).to_string(), "the job may not act with a secret it was never given");
}

#[tokio::test]
async fn a_reissued_session_token_is_not_the_credential_that_submitted_the_job() {
    let token = signed_session_token(r#"{"accessKey":"session-key","exp":4000000000}"#, "temp-secret");
    let cred = temp_account(&token);
    let app = state_holding("session-key", record(&cred));
    let submitter = bound(app, &cred);

    let reissued = temp_account(&signed_session_token(r#"{"accessKey":"session-key","exp":4000000001}"#, "temp-secret"));
    let app = state_holding("session-key", record(&reissued));
    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_CHANGED).to_string(), "a new session of the same account is a different credential");
}

#[tokio::test]
async fn a_credential_recreated_under_the_same_key_is_not_the_submitter() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);

    // The account was removed and created again: the same access key, a new record behind it.
    let recreated = UserIdentity { revoked_before: Timestamp::from_secs_nanos(3_000_000_000, 0), ..record(&cred) };
    let app = state_holding("worker-key", recreated);
    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_CHANGED).to_string(), "the revocation boundary of the record says the old credential is gone");
}

#[tokio::test]
async fn an_edit_that_keeps_the_credential_keeps_the_job() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);

    // A description, a later expiry, a refreshed group list: the credential itself is untouched, so the job keeps running
    // and reads the new groups on this start.
    let edited = UserIdentity { updated_at: Timestamp::from_secs_nanos(2_000_000_000, 0), credentials: auth::Credentials { groups: vec!["readers".to_string()], ..cred.clone() }, ..Default::default() };
    let app = state_holding("worker-key", edited);
    let principal = resolve(app, submitter).await.expect("an edit that keeps the credential keeps the job");
    assert_eq!(principal.groups, vec!["readers".to_string()], "the groups are read again for every start");
    assert_eq!(principal.typ, BATCH_SUBMITTER_USER);
}

#[tokio::test]
async fn an_account_of_the_root_acts_as_the_owner_of_its_job() {
    let cred = account("worker-key", "secret", ROOT_KEY);
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);

    let principal = resolve(app, submitter).await.expect("the credential is still the one that was bound");
    assert!(principal.owner, "a credential whose parent is the root account carries the authority of the account");
    assert!(!principal.temp && !principal.service);
}
