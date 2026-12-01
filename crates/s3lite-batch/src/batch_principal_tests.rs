//! The session policy the claims of a batch job submitter carry.
#![warn(unused_must_use)]
use super::*;

#[test]
fn a_principal_without_a_session_policy_claim_carries_no_policy() {
    assert!(batch_session_policy(&BatchJobPrincipal::default()).unwrap().is_none());
}

#[test]
fn a_session_policy_claim_that_is_not_text_refuses_the_principal() {
    let mut principal = BatchJobPrincipal::default();
    principal.claims.insert(SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::Value::Bool(true));
    let error = batch_session_policy(&principal).expect_err("a claim that is not a document is not a policy");
    assert!(s3lite_errkit::has(&error, &AuthTokenError::Authentication), "{error}");
}

#[test]
fn the_session_policy_of_a_claim_is_decoded_into_a_policy_the_job_can_decide_with() {
    let document = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:PutObject"],"Resource":["arn:aws:s3:::sealed/*"]}]}"#;
    let mut principal = BatchJobPrincipal::default();
    principal.claims.insert(SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::Value::String(document.to_string()));
    let policy = batch_session_policy(&principal).unwrap().expect("the claim is a policy document");
    assert_eq!(policy.version, "2012-10-17");
    assert_eq!(policy.statements.len(), 1);
    // A statement resource keeps only the part after the ARN prefix; a job names what it acts on the same way.
    assert!(policy.match_resource("sealed/contract.pdf"), "the decoded policy decides on the objects of the job");
    assert!(!policy.match_resource("other/x"), "and only on them");
}

#[test]
fn a_claim_that_holds_broken_json_is_a_refusal_and_not_a_missing_policy() {
    let mut principal = BatchJobPrincipal::default();
    principal.claims.insert(SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::Value::String("{ not a policy".to_string()));
    assert!(batch_session_policy(&principal).is_err(), "a broken session policy is never read as no policy at all");
}