use super::*;

#[tokio::test]
async fn an_action_the_policy_of_the_submitter_allows_passes() {
    let policies = Arc::new(TestBatchPolicies { mapped: Some(allow_get()), ..Default::default() });
    let app = state_with_policies(TestIam::empty_and_ready(), policies.clone());

    user_principal(app).authorize(get_request()).await.expect("the submitter's own policy allows the read");
    assert_eq!(*policies.asked.read(), vec![("s3:GetObject".to_string(), true, true)], "one decision reads the store once, under one snapshot");
}

#[tokio::test]
async fn an_action_the_submitter_has_no_policy_for_is_refused() {
    let app = state(TestBatchPolicies::default());

    let error = user_principal(app).authorize(get_request()).await.unwrap_err();
    assert!(is_batch_job_authz_error(&error), "no policy for an action is a decision, not a failure");
    assert_eq!(error.to_string(), "the batch job submitter is not allowed s3:GetObject on photos/a.jpg");
}

#[tokio::test]
async fn a_deny_in_the_policy_of_the_submitter_refuses_the_action() {
    let app = state(TestBatchPolicies { mapped: Some(deny_get()), ..Default::default() });

    let error = user_principal(app).authorize(get_request()).await.unwrap_err();
    assert_eq!(error.to_string(), "the batch job submitter is not allowed s3:GetObject on photos/a.jpg", "an explicit Deny wins over nothing");
}

#[tokio::test]
async fn a_policy_statement_that_needs_a_value_only_a_request_has_refuses_the_action() {
    let needs_prefix = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Deny","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"],"Condition":{"StringEquals":{"s3:prefix":"a/"}}}]}"#;
    let app = state(TestBatchPolicies { mapped: Some(policy_of(needs_prefix)), ..Default::default() });

    let error = user_principal(app).authorize(get_request()).await.unwrap_err();
    assert!(is_batch_job_authz_error(&error), "a statement the job cannot evaluate is a decision, not an outage");
    assert_eq!(error.to_string(), "the batch job submitter is not allowed s3:GetObject on photos/a.jpg: a policy statement depends on request context that a batch job does not have", "a Deny the job cannot answer is never skipped: skipping it could allow what a request with that context could not");
}

#[tokio::test]
async fn the_owner_of_the_account_needs_no_policy_and_no_snapshot() {
    let policies = Arc::new(TestBatchPolicies::default());
    let app = state_with_policies(TestIam::empty_and_ready(), policies.clone());
    let principal = BatchJobPrincipal { owner: true, ..user_principal(app) };

    principal.authorize(get_request()).await.expect("a job that acts as the account itself is not limited by a mapped policy");
    assert_eq!(*policies.asked.read(), vec![("s3:GetObject".to_string(), true, false)], "the owner needs no policy, so the store is not read under a snapshot");
}

#[tokio::test]
async fn a_credential_derived_from_the_root_account_needs_no_mapped_policy() {
    let app = state(TestBatchPolicies::default());
    let mut root = app.iam.active_cred.write();
    root.access_key = "root-account".to_string();
    drop(root);
    let principal = BatchJobPrincipal { temp: true, parent_user: "root-account".to_string(), ..user_principal(app) };

    principal.authorize(get_request()).await.expect("a session of the root account carries the authority of the account");
}

#[tokio::test]
async fn a_session_policy_that_does_not_allow_the_action_refuses_it() {
    let narrowed = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:ListBucket"],"Resource":["arn:aws:s3:::photos"]}]}"#;
    let app = state(TestBatchPolicies { mapped: Some(allow_get()), ..Default::default() });
    let principal = BatchJobPrincipal {
        temp: true,
        claims: HashMap::from([(crate::SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::Value::String(narrowed.to_string()))]),
        ..user_principal(app)
    };

    let error = principal.authorize(get_request()).await.unwrap_err();
    assert_eq!(error.to_string(), "the batch job submitter is not allowed s3:GetObject on photos/a.jpg", "the session policy of the submitter limits the job as it limits the request");
}

#[tokio::test]
async fn a_session_policy_never_grants_what_the_mapped_policy_does_not() {
    let granted = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#;
    let app = state(TestBatchPolicies::default());
    let principal = BatchJobPrincipal {
        temp: true,
        claims: HashMap::from([(crate::SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::Value::String(granted.to_string()))]),
        ..user_principal(app)
    };

    let error = principal.authorize(get_request()).await.unwrap_err();
    assert_eq!(error.to_string(), "the batch job submitter is not allowed s3:GetObject on photos/a.jpg", "a session policy only narrows the mapped policy of the credential");
}

#[tokio::test]
async fn a_session_policy_that_cannot_be_read_denies_everything_the_job_would_do() {
    let app = state(TestBatchPolicies { mapped: Some(allow_get()), ..Default::default() });
    let principal = BatchJobPrincipal {
        temp: true,
        claims: HashMap::from([(crate::SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::Value::String("not-a-policy".to_string()))]),
        ..user_principal(app)
    };

    let error = principal.authorize(get_request()).await.unwrap_err();
    assert!(is_batch_job_authz_error(&error), "an unreadable session policy is a refusal, never a permission");
}

#[tokio::test]
async fn a_service_account_has_to_carry_its_parent_and_its_policy_claim() {
    let app = state(TestBatchPolicies { mapped: Some(allow_get()), ..Default::default() });
    let service = BatchJobPrincipal { service: true, parent_user: "worker-key".to_string(), ..user_principal(app) };

    let error = service.authorize(get_request()).await.unwrap_err();
    assert_eq!(error.to_string(), "the batch job submitter is not allowed s3:GetObject on photos/a.jpg", "a service account whose token does not name its parent is not trusted");

    let claims = HashMap::from([
        (PARENT_CLAIM.to_string(), serde_json::Value::String("worker-key".to_string())),
        (iam_policy_claim_name_sa(), serde_json::Value::String(INHERITED_POLICY_TYPE.to_string())),
    ]);
    let service = BatchJobPrincipal { service: true, claims, ..service };
    service.authorize(get_request()).await.expect("the token of the service account says who it belongs to and which policy it runs on");
}

#[tokio::test]
async fn a_service_account_on_an_inherited_policy_ignores_a_session_policy() {
    let app = state(TestBatchPolicies { mapped: Some(allow_get()), ..Default::default() });
    let claims = HashMap::from([
        (PARENT_CLAIM.to_string(), serde_json::Value::String("worker-key".to_string())),
        (iam_policy_claim_name_sa(), serde_json::Value::String(INHERITED_POLICY_TYPE.to_string())),
        (crate::SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::Value::String(String::from_utf8(deny_get().marshal_json().unwrap()).expect("a policy document is text"))),
    ]);
    let service = BatchJobPrincipal { service: true, claims, ..user_principal(app) };

    service.authorize(get_request()).await.expect("an inherited policy is the mapped policy of the parent, not a session policy");
}

#[tokio::test]
async fn a_policy_the_store_does_not_know_refuses_the_action() {
    let app = state(TestBatchPolicies { failure: Some(IamError::NoSuchPolicy.to_string()), ..Default::default() });

    let error = user_principal(app).authorize(get_request()).await.unwrap_err();
    assert!(is_batch_job_authz_error(&error), "a policy that is gone is a decision: the job is refused");
}

#[tokio::test]
async fn a_policy_store_that_cannot_answer_leaves_the_job_for_a_later_start() {
    let app = state(TestBatchPolicies { failure: Some("the meta volume is not reachable".to_string()), ..Default::default() });

    let error = user_principal(app).authorize(get_request()).await.unwrap_err();
    assert!(is_batch_job_unavailable(&error), "an outage pauses the job instead of failing it: {error}");
    assert!(!is_batch_job_authz_error(&error));
}

#[test]
fn a_job_carries_the_identity_and_time_values_a_request_would() {
    let app = state(TestBatchPolicies::default());
    let values = user_principal(app).condition_values(&get_request());

    assert_eq!(values.get("username"), Some(&vec!["worker-key".to_string()]), "a static credential is named by its own access key");
    assert_eq!(values.get("userid"), Some(&vec!["worker-key".to_string()]));
    assert_eq!(values.get("principaltype"), Some(&vec!["User".to_string()]));
    assert_eq!(values.get("authType"), Some(&vec![BATCH_AUTHZ_MARKER.to_string()]), "an authorization plugin has to see that this is a job and not a request");
    assert_eq!(values.get("groups"), Some(&vec!["readers".to_string()]), "the groups of the submitter are read again for every action");
    for key in ["CurrentTime", "EpochTime"] {
        assert!(values.get(key).is_some_and(|values| values.len() == 1 && !values[0].is_empty()), "the job carries the time of its own decision: {key}");
    }
}

#[test]
fn a_session_of_the_root_account_is_evaluated_as_the_account() {
    let app = state(TestBatchPolicies::default());
    app.iam.active_cred.write().access_key = "root-account".to_string();
    let principal = BatchJobPrincipal { temp: true, access_key: "session-key".to_string(), parent_user: "root-account".to_string(), ..user_principal(app) };
    let values = principal.condition_values(&get_request());

    assert_eq!(values.get("username"), Some(&vec!["root-account".to_string()]), "a derived credential is named by its parent");
    assert_eq!(values.get("principaltype"), Some(&vec!["Account".to_string()]));

    let assumed = BatchJobPrincipal { temp: true, access_key: "session-key".to_string(), parent_user: "worker-key".to_string(), claims: HashMap::from([("role".to_string(), serde_json::Value::String("reader".to_string()))]), ..user_principal(app) };
    let assumed_values = assumed.condition_values(&get_request());
    assert_eq!(assumed_values.get("username"), Some(&vec!["worker-key".to_string()]), "a session of a user is named by that user");
    assert_eq!(assumed_values.get("principaltype"), Some(&vec!["AssumedRole".to_string()]), "a credential with claims that is not the account itself is a session");
}
