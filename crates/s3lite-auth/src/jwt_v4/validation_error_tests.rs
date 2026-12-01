use super::*;
use crate::jwt_v4::{VALIDATION_ERROR_EXPIRED, VALIDATION_ERROR_UNVERIFIABLE};

#[test]
fn a_validation_error_with_nothing_to_report_is_valid() {
    let empty = ValidationError::default();
    assert!(empty.valid());
    assert_eq!(empty.errors, 0);
    assert!(!empty.is(VALIDATION_ERROR_EXPIRED));
    assert_eq!(empty.error(), "token is invalid", "with neither an inner cause nor a text it still has a message");
    assert_eq!(empty.to_string(), "token is invalid");
}

#[test]
fn the_message_of_a_validation_error_prefers_the_inner_cause() {
    let with_text = ValidationError { inner: None, errors: VALIDATION_ERROR_EXPIRED, text: "Token is expired".to_string() };
    assert_eq!(with_text.error(), "Token is expired");
    assert!(with_text.is(VALIDATION_ERROR_EXPIRED));
    assert!(!with_text.is(VALIDATION_ERROR_UNVERIFIABLE));
    assert!(!with_text.valid());

    let with_inner = ValidationError { inner: Some(anyhow::anyhow!("the key function failed")), errors: VALIDATION_ERROR_UNVERIFIABLE, text: "ignored".to_string() };
    assert_eq!(with_inner.error(), "the key function failed");
    assert_eq!(with_inner.to_string(), "the key function failed");
    assert!(std::error::Error::source(&with_inner).is_none());
}

#[test]
fn a_flag_test_asks_about_one_flag_at_a_time() {
    let both = ValidationError { inner: None, errors: VALIDATION_ERROR_EXPIRED | VALIDATION_ERROR_UNVERIFIABLE, text: String::new() };
    assert!(both.is(VALIDATION_ERROR_EXPIRED));
    assert!(both.is(VALIDATION_ERROR_UNVERIFIABLE));
    assert!(!both.is(crate::jwt_v4::VALIDATION_ERROR_AUDIENCE));
    assert!(both.is(VALIDATION_ERROR_EXPIRED | crate::jwt_v4::VALIDATION_ERROR_AUDIENCE), "one matching bit is enough");
}