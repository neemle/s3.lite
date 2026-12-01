//! The error a key rotation job refuses its definition with, as the job report shows it.
#![warn(unused_must_use)]
use super::*;

#[test]
fn the_rotation_job_error_prints_the_description_it_was_made_of() {
    let refusal = BatchKeyRotationJobError::new("The specified source bucket does not exist");
    assert_eq!(refusal.error(), "The specified source bucket does not exist");
    assert_eq!(refusal.to_string(), refusal.error(), "the job report prints the error itself");
    assert!(BatchKeyRotationJobError::default().error().is_empty(), "an empty error has no description at all");
}

#[test]
fn a_rotation_refusal_keeps_its_type_under_the_context_of_the_validation() {
    let refusal = anyhow::Error::new(BatchKeyRotationJobError::new("bucket \"sealed\" is gone")).context("checking the source");
    let found = s3lite_errkit::find::<_, BatchKeyRotationJobError>(&refusal).expect("the refusal is still there under the context");
    assert_eq!(found.description, "bucket \"sealed\" is gone");
}