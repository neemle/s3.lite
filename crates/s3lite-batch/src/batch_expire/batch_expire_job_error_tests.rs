//! The error a batch expire job refuses its definition with, as the job report shows it.
#![warn(unused_must_use)]
use super::*;

#[test]
fn the_expire_job_error_prints_the_description_it_was_made_of() {
    let refusal = BatchExpireJobError::new("Bucket argument missing");
    assert_eq!(refusal.error(), "Bucket argument missing");
    assert_eq!(refusal.to_string(), refusal.error(), "the job report prints the error itself");
    assert!(BatchExpireJobError::default().error().is_empty(), "an empty error has no description at all");
}

#[test]
fn an_expire_refusal_keeps_its_type_under_the_context_of_the_validation() {
    let refusal = anyhow::Error::new(BatchExpireJobError::new("The specified source bucket does not exist")).context("validating the job");
    let found = s3lite_errkit::find::<_, BatchExpireJobError>(&refusal).expect("the refusal is still there under the context");
    assert_eq!(found.description, "The specified source bucket does not exist");
}