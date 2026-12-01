//! The cause a request reports when the checksum headers themselves cannot be used.
use super::*;
use crate::internal::hash::reader::ERR_INVALID_CHECKSUM;
use crate::prelude::Error;

#[test]
fn the_error_names_the_problem_and_survives_wrapping() {
    assert_eq!(ERR_INVALID_CHECKSUM.to_string(), "invalid checksum");
    let error = Error::from(ERR_INVALID_CHECKSUM.clone());
    assert_eq!(error.to_string(), "invalid checksum");
    assert!(s3lite_errkit::find::<_, InvalidChecksumError>(&error).is_some());
}