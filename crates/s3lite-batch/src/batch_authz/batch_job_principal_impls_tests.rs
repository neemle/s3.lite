//! What a batch job may do: every action of the job is evaluated as the submitter, with its policies and without a request.
#![warn(unused_must_use)]

use super::*;
use anyhow::anyhow;
use crate::batch_authz::constants::BATCH_SUBMITTER_USER;
use crate::pkg::policy::condition;
use s3lite_ctx::Ctx;
use crate::tests::{TestBatchPolicies, TestIam, state_with_batch_authz, state_with_policies};
use crate::{AppState, is_batch_job_authz_error, is_batch_job_unavailable};
use std::sync::Arc;

fn policy_of(document: &str) -> policy::Policy {
    policy::Policy::unmarshal_json(document.as_bytes()).expect("a valid policy document")
}

fn allow_get() -> policy::Policy {
    policy_of(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#)
}

fn deny_get() -> policy::Policy {
    policy_of(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Deny","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#)
}

// A process state whose IAM has loaded and answers for the batch policy port.
fn state(policies: TestBatchPolicies) -> &'static AppState {
    state_with_batch_authz(TestIam::empty_and_ready(), policies)
}

fn user_principal(app: &'static AppState) -> BatchJobPrincipal {
    BatchJobPrincipal {
        auth: Some(AuthCtx::of(app)),
        ctx: Ctx::background(),
        typ: BATCH_SUBMITTER_USER.to_string(),
        access_key: "worker-key".to_string(),
        parent_user: "worker-key".to_string(),
        groups: vec!["readers".to_string()],
        ..Default::default()
    }
}

fn get_request() -> BatchAuthzRequest {
    BatchAuthzRequest { action: policy::GET_OBJECT_ACTION, bucket: "photos".to_string(), object: "a.jpg".to_string(), ..Default::default() }
}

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

#[test]
fn the_claims_of_the_submitter_become_condition_values_as_a_request_has_them() {
    let app = state(TestBatchPolicies::default());
    let principal = BatchJobPrincipal {
        claims: HashMap::from([
            (crate::LDAP_USER.to_string(), serde_json::Value::String("cn=ann,dc=example,dc=com".to_string())),
            (crate::LDAP_USER_N.to_string(), serde_json::Value::String("ann".to_string())),
            ("jwt:role".to_string(), serde_json::Value::Number(7.into())),
        ]),
        ..user_principal(app)
    };
    let values = principal.condition_values(&get_request());

    assert_eq!(values.get("user"), Some(&vec!["cn=ann,dc=example,dc=com".to_string()]), "the DN of the LDAP user is the value the ldap:user condition key reads");
    assert_eq!(values.get("username"), Some(&vec!["ann".to_string()]), "the short login name of an LDAP session replaces the name of the credential");
    assert!(!values.contains_key("jwt:role"), "only the text of a claim is a condition value");
}

#[test]
fn a_claim_never_stands_for_a_value_of_the_object_or_of_the_job() {
    let app = state(TestBatchPolicies::default());
    let principal = BatchJobPrincipal {
        claims: HashMap::from([("prefix".to_string(), serde_json::Value::String("from-a-claim".to_string())), ("versionid".to_string(), serde_json::Value::String("from-a-claim".to_string()))]),
        ..user_principal(app)
    };
    let request = BatchAuthzRequest { version_id: "v3".to_string(), values: HashMap::from([(condition::S3_PREFIX.name().to_string(), vec!["a/".to_string()])]), ..get_request() };
    let values = principal.condition_values(&request);

    assert_eq!(values.get("prefix"), Some(&vec!["a/".to_string()]), "the prefix the job walks is the value, not whatever a claim says");
    assert_eq!(values.get("versionid"), Some(&vec!["v3".to_string()]), "the version the action addresses is the value");
}

#[test]
fn the_version_and_the_stored_tags_of_the_object_are_conditions_of_the_job() {
    let app = state(TestBatchPolicies::default());
    let request = BatchAuthzRequest { tags: "k1=v1&k2=v2".to_string(), ..get_request() };
    let values = user_principal(app).condition_values(&request);

    assert_eq!(values.get(&path_join(&["ExistingObjectTag", "k1"])), Some(&vec!["v1".to_string()]), "a policy may condition the job on the tags the object carries");
    assert_eq!(values.get(&path_join(&["ExistingObjectTag", "k2"])), Some(&vec!["v2".to_string()]));
}

#[test]
fn the_groups_of_the_claims_win_over_the_groups_of_the_principal() {
    let app = state(TestBatchPolicies::default());
    let principal = BatchJobPrincipal { claims: HashMap::from([("groups".to_string(), serde_json::json!(["ldap-a", "ldap-b"]))]), ..user_principal(app) };

    assert_eq!(principal.condition_values(&get_request()).get("groups"), Some(&vec!["ldap-a".to_string(), "ldap-b".to_string()]), "an LDAP session carries its groups in its token");

    let without = BatchJobPrincipal { groups: Vec::new(), ..user_principal(app) };
    assert_eq!(without.condition_values(&get_request()).contains_key("groups"), false, "a credential with no group carries no group value");
}

// The arguments authorize() builds for one action, so a test can hand them to authorize_args directly.
fn args_of(principal: &BatchJobPrincipal, request: &BatchAuthzRequest) -> policy::Args {
    policy::Args {
        account_name: principal.access_key.clone(),
        groups: principal.groups.clone(),
        action: request.action,
        bucket_name: request.bucket.clone(),
        object_name: request.object.clone(),
        condition_values: principal.condition_values(request),
        is_owner: principal.owner,
        claims: principal.claims.clone(),
        ..Default::default()
    }
}

#[tokio::test]
async fn a_decision_without_a_request_names_only_the_action_the_job_cannot_take() {
    let no_policy = state(TestBatchPolicies::default());
    let principal = user_principal(no_policy);
    let error = principal.authorize_args(args_of(&principal, &get_request()), None).await.unwrap_err();
    assert_eq!(error.to_string(), "the batch job submitter is not allowed s3:GetObject", "with no request there is no bucket and object to name in the refusal");

    let allowed = state(TestBatchPolicies { mapped: Some(allow_get()), ..Default::default() });
    let principal = user_principal(allowed);
    principal.authorize_args(args_of(&principal, &get_request()), None).await.expect("the mapped policy decides on its own when there is no request context to drop");
}

#[tokio::test]
async fn an_allow_of_the_session_policy_that_needs_tags_the_job_does_not_read_narrows_the_decision() {
    // The session policy grants the read only for a version that carries no env tag. A Null condition holds for a
    // key that is simply absent, so evaluated without the tags it would grant the read for every version.
    let grant = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"],"Condition":{"Null":{"s3:ExistingObjectTag/env":true}}}]}"#;
    let app = state(TestBatchPolicies { mapped: Some(allow_get()), session: Some(policy_of(grant)), ..Default::default() });
    let principal = BatchJobPrincipal {
        temp: true,
        claims: HashMap::from([(crate::SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::Value::String(grant.to_string()))]),
        ..user_principal(app)
    };

    // A job that acts on a version without reading its tags does not have that key: the Allow is dropped, the
    // session policy left over grants nothing, and the job is refused although its mapped policy allows the read.
    let blind = BatchAuthzRequest { tags_unknown: true, ..get_request() };
    let error = principal.authorize(blind).await.unwrap_err();
    assert_eq!(error.to_string(), "the batch job submitter is not allowed s3:GetObject on photos/a.jpg", "an Allow the job cannot evaluate stands for nothing, and the session policy narrowed to nothing refuses the read");

    // The same job that reads the tags of the version is decided by the Allow as written: this version carries no env tag, so it holds.
    let read = BatchAuthzRequest { tags: "team=x".to_string(), ..get_request() };
    principal.authorize(read).await.expect("a job that reads the tags the session policy conditions on is decided by that Allow as it was written");
}

#[tokio::test]
async fn the_session_policy_of_a_service_account_that_carries_its_own_policy_limits_the_job() {
    let claims_of = |policy_type: &str, session: policy::Policy| HashMap::from([
        (PARENT_CLAIM.to_string(), serde_json::Value::String("worker-key".to_string())),
        (iam_policy_claim_name_sa(), serde_json::Value::String(policy_type.to_string())),
        (crate::SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::Value::String(String::from_utf8(session.marshal_json().unwrap()).expect("a policy document is text"))),
    ]);

    let app = state(TestBatchPolicies { mapped: Some(allow_get()), session: Some(deny_get()), ..Default::default() });
    let service = BatchJobPrincipal { service: true, claims: claims_of(crate::EMBEDDED_POLICY_TYPE, deny_get()), ..user_principal(app) };
    let error = service.authorize(get_request()).await.unwrap_err();
    assert_eq!(error.to_string(), "the batch job submitter is not allowed s3:GetObject on photos/a.jpg", "a service account on its own policy is limited by that policy, not only by the mapped one");

    let app = state(TestBatchPolicies { mapped: Some(allow_get()), session: Some(allow_get()), ..Default::default() });
    let service = BatchJobPrincipal { service: true, claims: claims_of(crate::EMBEDDED_POLICY_TYPE, allow_get()), ..user_principal(app) };
    service.authorize(get_request()).await.expect("the policy the token carries is evaluated, so it lets the job read what it names");
}

struct NoRouteToThePolicyEndpoint;

impl reqwest::dns::Resolve for NoRouteToThePolicyEndpoint {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        assert_eq!(name.as_str(), "authorization.invalid", "the plugin decides over the endpoint its configuration names");
        Box::pin(std::future::ready(Err(std::io::Error::other("the policy endpoint cannot be reached").into())))
    }
}

#[tokio::test]
async fn a_job_with_an_authorization_plugin_that_cannot_be_reached_waits_for_a_later_start() {
    let policies = Arc::new(TestBatchPolicies { mapped: Some(allow_get()), ..Default::default() });
    let app = state_with_policies(TestIam::empty_and_ready(), policies.clone());
    let transport = reqwest::Client::builder().no_proxy().dns_resolver(Arc::new(NoRouteToThePolicyEndpoint)).build().expect("a client that never reaches the network");
    let plugin = crate::internal::config::policy::plugin::new(crate::internal::config::policy::plugin::Args {
        url: Some(crate::pkg::net::parse_httpurl("http://authorization.invalid/decide").expect("an http endpoint")),
        transport: Some(transport),
        ..Default::default()
    }).expect("an endpoint alone configures a plugin");
    app.iam.set_authz_plugin(Some(Arc::new(plugin)));

    let error = user_principal(app).authorize(get_request()).await.unwrap_err();
    assert!(is_batch_job_unavailable(&error), "an unreachable plugin is neither an allow nor a denial: {error}");
    assert!(error.to_string().starts_with("authorization plugin: "), "the job says which dependency was unavailable: {error}");
    assert_eq!(*policies.asked.read(), vec![("s3:GetObject".to_string(), false, false)], "with a plugin the local mapped policies are not read, and no snapshot is taken for them");
}

#[test]
fn a_tag_set_the_parser_refuses_carries_no_tag_condition_for_the_job() {
    let app = state(TestBatchPolicies::default());
    let request = BatchAuthzRequest { tags: "k1=v1&k1=v2".to_string(), ..get_request() };
    let values = user_principal(app).condition_values(&request);

    assert!(!values.contains_key(&path_join(&["ExistingObjectTag", "k1"])), "a tag set that repeats a key is not read as tags: the job carries no tag value rather than an arbitrary one");
    assert_eq!(values.get("username"), Some(&vec!["worker-key".to_string()]), "the identity values of the job are unaffected by the unreadable tags");
}

// The arguments of one action of a job, as the job builds them for a decision.
fn start_args() -> policy::Args {
    policy::Args {
        account_name: "worker-key".to_string(),
        groups: vec!["readers".to_string()],
        action: policy::GET_OBJECT_ACTION,
        bucket_name: "photos".to_string(),
        object_name: "a.jpg".to_string(),
        ..Default::default()
    }
}

#[tokio::test]
async fn an_authorization_plugin_that_allows_the_action_lets_the_job_do_it() {
    let policies = Arc::new(TestBatchPolicies { mapped: Some(deny_get()), ..Default::default() });
    let app = state_with_policies(TestIam::empty_and_ready(), policies.clone());

    user_principal(app).authorize_args_with_plugin(start_args(), Some(&get_request()), Some(Box::pin(std::future::ready(Ok(true))))).await
        .expect("the plugin answers for the account, so its allow is the decision");
    assert_eq!(*policies.asked.read(), vec![("s3:GetObject".to_string(), false, false)], "with a plugin the mapped policies are not asked for and no snapshot stands behind them");
}

#[tokio::test]
async fn an_authorization_plugin_that_denies_the_action_refuses_the_job() {
    let app = state(TestBatchPolicies { mapped: Some(allow_get()), ..Default::default() });

    let error = user_principal(app).authorize_args_with_plugin(start_args(), Some(&get_request()), Some(Box::pin(std::future::ready(Ok(false))))).await.unwrap_err();
    assert!(is_batch_job_authz_error(&error), "a refusal from the plugin is a decision, not a failure: {error}");
    assert_eq!(error.to_string(), "the batch job submitter is not allowed s3:GetObject on photos/a.jpg", "the job is refused for the action it asked, whatever its own policy says");
}

#[tokio::test]
async fn an_authorization_plugin_that_fails_leaves_the_job_for_a_later_start() {
    let app = state(TestBatchPolicies { mapped: Some(allow_get()), ..Default::default() });

    let error = user_principal(app).authorize_args_with_plugin(start_args(), Some(&get_request()), Some(Box::pin(std::future::ready(Err(anyhow!("the policy service is down")))))).await.unwrap_err();
    assert!(is_batch_job_unavailable(&error), "a plugin that did not answer is neither an allow nor a denial: {error}");
    assert_eq!(error.to_string(), "authorization plugin: the policy service is down", "the job names the dependency that failed, so a retry can be decided on it");
}

#[tokio::test]
async fn the_session_policy_of_the_submitter_limits_the_job_even_when_the_plugin_allows() {
    let narrowed = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:ListBucket"],"Resource":["arn:aws:s3:::photos"]}]}"#;
    let claims = HashMap::from([(crate::SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::Value::String(narrowed.to_string()))]);
    let app = state(TestBatchPolicies::default());
    let principal = BatchJobPrincipal { temp: true, claims: claims.clone(), ..user_principal(app) };
    let mut args = start_args();
    args.claims = claims;

    let error = principal.authorize_args_with_plugin(args, Some(&get_request()), Some(Box::pin(std::future::ready(Ok(true))))).await.unwrap_err();
    assert!(is_batch_job_authz_error(&error), "the session policy refuses on its own: {error}");
    assert_eq!(error.to_string(), "the batch job submitter is not allowed s3:GetObject on photos/a.jpg", "a plugin cannot grant past what the credential of the submitter carries");
}
