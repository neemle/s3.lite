//! Who submitted a batch job, and what a policy may decide about it once the request is gone.
#![warn(unused_must_use)]
use super::*;
use anyhow::anyhow;
use crate::tests::{TestBatchPolicies, TestIam, state_with_batch_authz};
use crate::{AppState, UserIdentity, iam_policy_claim_name_sa, is_batch_job_authz_error, is_batch_job_unavailable};
use s3lite_time::Timestamp;

fn supplied_keys(keys: &[&str]) -> HashMap<String, bool> {
    keys.iter().map(|key| (key.to_string(), true)).collect()
}

fn policy_of(document: &str) -> policy::Policy {
    policy::Policy::unmarshal_json(document.as_bytes()).expect("a valid policy document")
}

fn statement_of(document: &str) -> policy::Statement {
    policy_of(document).statements.remove(0)
}

fn object_args() -> policy::Args {
    policy::Args { action: policy::GET_OBJECT_ACTION, account_name: "owner".to_string(), bucket_name: "photos".to_string(), object_name: "a.jpg".to_string(), ..Default::default() }
}

// A statement that may apply to the job but needs the prefix of a listing: request context the job does not have.
const NEEDING_PREFIX: &str = r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"],"Condition":{"StringEquals":{"s3:prefix":"a/"}}}"#;
const PLAIN_ALLOW: &str = r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}"#;
const DENY_NEEDING_PREFIX: &str = r#"{"Effect":"Deny","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"],"Condition":{"StringEquals":{"s3:prefix":"a/"}}}"#;
// A second Allow that needs the prefix of a listing. It differs from NEEDING_PREFIX, so the parsed policy keeps both statements.
const NEEDING_PREFIX_OTHER: &str = r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"],"Condition":{"StringEquals":{"s3:prefix":"b/"}}}"#;

fn policy_of_statements(statements: &[&str]) -> policy::Policy {
    policy_of(&format!(r#"{{"Version":"2012-10-17","Statement":[{}]}}"#, statements.join(",")))
}

#[test]
fn the_submitter_type_is_the_kind_of_credential_that_was_bound() {
    let user = auth::Credentials { access_key: "user-key".to_string(), secret_key: "secret".to_string(), ..Default::default() };
    assert_eq!(batch_submitter_type(&user), BATCH_SUBMITTER_USER, "a long-lived credential of a user");

    let temp = auth::Credentials { session_token: "token".to_string(), expiration: Timestamp::from_secs_nanos(4_000_000_000, 0), ..user.clone() };
    assert_eq!(batch_submitter_type(&temp), BATCH_SUBMITTER_TEMPORARY, "a session token that expires is a temporary credential");

    let service = auth::Credentials { parent_user: "owner".to_string(), claims: HashMap::from([(iam_policy_claim_name_sa(), serde_json::Value::String("inherited".to_string()))]), ..user.clone() };
    assert_eq!(batch_submitter_type(&service), BATCH_SUBMITTER_SERVICE, "a credential issued for a service account");

    let expired = auth::Credentials { session_token: "token".to_string(), ..user.clone() };
    assert_eq!(batch_submitter_type(&expired), BATCH_SUBMITTER_USER, "a token without an expiry is not a session");
}

#[test]
fn the_binding_follows_the_secret_the_session_token_and_the_parent() {
    let cred = auth::Credentials { access_key: "user-key".to_string(), secret_key: "secret".to_string(), parent_user: "owner".to_string(), ..Default::default() };
    let binding = batch_submitter_binding(BATCH_SUBMITTER_USER, &cred);
    assert_eq!(binding.len(), 32, "an HMAC of SHA-256");
    assert_eq!(binding, batch_submitter_binding(BATCH_SUBMITTER_USER, &cred), "the same credential always gives the same binding");

    for changed in [
        auth::Credentials { secret_key: "another-secret".to_string(), ..cred.clone() },
        auth::Credentials { session_token: "a-reissued-token".to_string(), ..cred.clone() },
        auth::Credentials { parent_user: "another-owner".to_string(), ..cred.clone() },
    ] {
        assert_ne!(binding, batch_submitter_binding(BATCH_SUBMITTER_USER, &changed), "a rotated or reissued credential is not the one that submitted the job");
    }
    assert_ne!(binding, batch_submitter_binding(BATCH_SUBMITTER_TEMPORARY, &cred), "the kind of the credential is part of the fingerprint");
}

#[test]
fn a_binding_is_equal_only_when_every_byte_of_it_is() {
    assert!(hmac_equal(b"the-binding", b"the-binding"));
    assert!(!hmac_equal(b"the-binding", b"the-bindinG"));
    assert!(!hmac_equal(b"the-binding", b"the-bindin"), "a truncated binding is not the binding");
    assert!(!hmac_equal(b"", b"x"));
}

#[test]
fn the_session_policy_claim_is_decoded_once_for_the_job() {
    let document = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#;
    let mut claims = HashMap::from([(policy::SESSION_POLICY_NAME.to_string(), serde_json::Value::String(base64::engine::general_purpose::STANDARD.encode(document)))]);
    decode_batch_session_policy(&mut claims).expect("a session policy the job can evaluate");

    let decoded = claims.get(&SESSION_POLICY_NAME_EXTRACTED.to_string()).expect("the decoded session policy").as_str().expect("text");
    assert_eq!(policy::Policy::unmarshal_json(decoded.as_bytes()).expect("the policy reads back").statements.len(), 1);
}

#[test]
fn a_claim_that_is_not_a_policy_refuses_the_principal() {
    let mut object_claim = HashMap::from([(policy::SESSION_POLICY_NAME.to_string(), serde_json::json!({ "Effect": "Allow" }))]);
    assert_eq!(decode_batch_session_policy(&mut object_claim).unwrap_err().to_string(), AuthTokenError::Authentication.to_string());

    let mut broken_base64 = HashMap::from([(policy::SESSION_POLICY_NAME.to_string(), serde_json::Value::String("not base64 @@".to_string()))]);
    assert_eq!(decode_batch_session_policy(&mut broken_base64).unwrap_err().to_string(), AuthTokenError::Authentication.to_string(), "a claim that cannot be decoded is not an empty policy");

    let mut without = HashMap::new();
    decode_batch_session_policy(&mut without).expect("a principal without a session policy is fine");
    assert!(without.is_empty(), "nothing is added when there is nothing to decode");
}

#[test]
fn a_condition_key_is_answered_by_the_job_or_by_the_verified_token() {
    let supplied = supplied_keys(&["s3:prefix"]);
    assert!(batch_key_supplied(&supplied, "s3:prefix"));
    assert!(batch_key_supplied(&supplied, "s3:prefix/a/"), "the tag of a key condition is still the same condition key");
    assert!(batch_key_supplied(&HashMap::new(), "jwt:sub"), "a claim of the verified token is always there");
    assert!(batch_key_supplied(&HashMap::new(), "ldap:username"), "so is a claim of the directory");
    assert!(!batch_key_supplied(&supplied, "s3:versionid"), "a key the job did not answer is not answered");
    assert!(!batch_key_supplied(&supplied, "aws:username"));
}

#[test]
fn the_keys_of_the_object_and_of_the_job_are_never_taken_from_a_claim() {
    for key in ["versionid", "prefix", "authtype", "existingobjecttag/env", "requestobjecttag/env", "x-amz-storage-class", "object-lock-mode"] {
        assert!(is_job_condition_key(key), "{key} belongs to the object or to the job");
    }
    for key in ["aws:username", "s3:prefix", "groups", "existingobjecttag", ""] {
        assert!(!is_job_condition_key(key), "{key} may be carried by a claim of the submitter");
    }
}

#[test]
fn a_refusal_names_the_action_and_the_exact_resource() {
    let bucket_action = BatchAuthzRequest { action: policy::LIST_BUCKET_ACTION, bucket: "photos".to_string(), ..Default::default() };
    assert_eq!(batch_denied_reason(&bucket_action), "the batch job submitter is not allowed s3:ListBucket on photos");

    let version = BatchAuthzRequest { action: policy::GET_OBJECT_ACTION, object: "a.jpg".to_string(), version_id: "v1".to_string(), ..bucket_action.clone() };
    assert_eq!(batch_denied_reason(&version), "the batch job submitter is not allowed s3:GetObject on photos/a.jpg (versionId v1)");

    let object = BatchAuthzRequest { object: "a.jpg".to_string(), ..bucket_action };
    assert_eq!(batch_denied_reason(&object), "the batch job submitter is not allowed s3:ListBucket on photos/a.jpg");
}

#[test]
fn a_resource_variable_the_job_cannot_fill_is_followed_as_resource_match_does() {
    assert!(batch_unsupplied_variable("arn:aws:s3:::photos/${aws:username}/*", &HashMap::new()));
    assert!(!batch_unsupplied_variable("arn:aws:s3:::photos/${aws:username}/*", &supplied_keys(&["aws:username"])));
    assert!(batch_unsupplied_variable("arn:aws:s3:::photos/${aws:username}/${aws:groups}", &supplied_keys(&["aws:username"])), "the second variable is still unsupplied");
    assert!(!batch_unsupplied_variable("arn:aws:s3:::photos/${notakey}/*", &HashMap::new()), "an unsupported variable stays literal text");
    assert!(!batch_unsupplied_variable("arn:aws:s3:::photos/${aws:username", &HashMap::new()), "an unterminated variable is literal text");
    assert!(!batch_unsupplied_variable("arn:aws:s3:::photos/a.jpg", &HashMap::new()));
}

#[test]
fn a_statement_that_cannot_apply_to_the_action_needs_no_request_context() {
    let args = object_args();
    let nothing = HashMap::new();

    let other_action = statement_of(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:PutObject"],"Resource":["arn:aws:s3:::photos/*"],"Condition":{"StringEquals":{"s3:prefix":"a/"}}}]}"#);
    assert!(!batch_statement_needs_request(&other_action, &args, &nothing), "the action rules the statement out before its conditions are read");

    let not_action = statement_of(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","NotAction":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"],"Condition":{"StringEquals":{"s3:prefix":"a/"}}}]}"#);
    assert!(!batch_statement_needs_request(&not_action, &args, &nothing));

    let any_action = statement_of(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Resource":["arn:aws:s3:::photos/*"],"Condition":{"StringEquals":{"s3:prefix":"a/"}}}]}"#);
    assert!(batch_statement_needs_request(&any_action, &args, &nothing), "a statement without an Action covers every action");
}

#[test]
fn a_statement_whose_resources_rule_the_job_out_needs_nothing() {
    let args = object_args();
    let other_bucket = statement_of(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::other/*"],"Condition":{"StringEquals":{"s3:prefix":"a/"}}}]}"#);
    assert!(!batch_statement_needs_request(&other_bucket, &args, &HashMap::new()), "a resource that does not match photos decides the statement out, whatever its conditions need");

    let variable_resource = statement_of(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/${aws:username}/*"]}]}"#);
    assert!(batch_statement_needs_request(&variable_resource, &args, &HashMap::new()), "a resource holding a variable might match, so it may apply");
}

#[test]
fn a_condition_key_or_value_the_job_does_not_answer_needs_a_request() {
    let args = object_args();
    let tag_condition = statement_of(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"],"Condition":{"StringEquals":{"s3:ExistingObjectTag/env":"test"}}}]}"#);
    assert!(batch_statement_needs_request(&tag_condition, &args, &HashMap::new()), "the tags of the version are a key the job did not answer");
    assert!(!batch_statement_needs_request(&tag_condition, &args, &supplied_keys(&["s3:ExistingObjectTag"])), "the read tags answer it, and the value holds no variable");

    let value_variable = statement_of(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"],"Condition":{"StringEquals":{"s3:versionid":"${aws:username}"}}}]}"#);
    assert!(batch_statement_needs_request(&value_variable, &args, &supplied_keys(&["s3:versionid"])), "the key is answered but the job has no username to substitute");
    assert!(!batch_statement_needs_request(&value_variable, &args, &supplied_keys(&["s3:versionid", "aws:username"])));
}

#[test]
fn an_allow_that_needs_the_request_context_grants_nothing_to_the_job() {
    let args = object_args();
    let nothing = HashMap::new();

    let (kept, dropped, refuses) = batch_context_free(None, &args, &nothing);
    assert!(kept.is_none() && !dropped && !refuses, "no policy decides nothing");

    let (kept, dropped, refuses) = batch_context_free(Some(policy_of_statements(&[PLAIN_ALLOW])), &args, &nothing);
    assert!(!dropped && !refuses);
    assert_eq!(kept.expect("the policy is kept").statements.len(), 1, "an Allow the job can answer stays");

    let (kept, dropped, refuses) = batch_context_free(Some(policy_of_statements(&[NEEDING_PREFIX, PLAIN_ALLOW])), &args, &nothing);
    assert!(dropped && !refuses);
    let kept = kept.expect("a policy without the dropped Allow");
    assert_eq!(kept.version, "2012-10-17", "the new policy is the same policy, narrowed");
    assert_eq!(kept.statements.len(), 1);
    assert!(kept.statements[0].conditions.is_empty(), "the statement that needed the listing prefix is gone");
}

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
