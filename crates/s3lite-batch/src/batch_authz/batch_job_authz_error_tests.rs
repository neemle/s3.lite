//! The refusal a batch job gets for its submitter: it ends the job and is printed as it is.
#![warn(unused_must_use)]
use super::*;
use crate::batch_authz::constants::{ERR_BATCH_JOB_CHANGED, ERR_BATCH_JOB_INVALID, ERR_BATCH_JOB_RESUBMIT, ERR_BATCH_JOB_SECTIONS};

#[test]
fn an_authorization_refusal_prints_the_reason_it_carries() {
    let refusal = BatchJobAuthzError { reason: "the credential that submitted the batch job is no longer valid".to_string() };
    assert_eq!(refusal.error(), refusal.reason);
    assert_eq!(refusal.to_string(), refusal.error(), "the job report prints the reason itself");
    assert!(BatchJobAuthzError::default().error().is_empty(), "a refusal without a reason says nothing");
}

#[test]
fn a_refusal_is_still_found_under_the_context_it_was_wrapped_in() {
    let wrapped = anyhow::Error::new(BatchJobAuthzError { reason: "the submitter is gone".to_string() }).context("authorizing the job");
    let found = s3lite_errkit::find::<_, BatchJobAuthzError>(&wrapped).expect("the refusal keeps its type under the context");
    assert_eq!(found.reason, "the submitter is gone");
}

#[test]
fn the_standing_refusals_are_three_different_answers_of_the_submitter() {
    let reasons = [ERR_BATCH_JOB_RESUBMIT.error(), ERR_BATCH_JOB_CHANGED.error(), ERR_BATCH_JOB_INVALID.error()];
    for reason in reasons.iter() {
        assert!(!reason.is_empty(), "a standing refusal says something");
        assert!(reason.ends_with("again") || reason.ends_with("valid"), "{reason}");
    }
    assert_ne!(reasons[0], reasons[1]);
    assert_ne!(reasons[1], reasons[2]);
    assert_ne!(reasons[0], reasons[2]);
    assert_eq!(ERR_BATCH_JOB_SECTIONS.error(), "a batch job must define exactly one job type");
}