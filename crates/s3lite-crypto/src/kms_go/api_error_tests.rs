//! An API error of a KES/KMS server is its message: the status only describes how this server said it.
use super::*;

#[test]
fn two_errors_are_the_same_when_their_messages_are_equal() {
    let exists = ApiError { status: 400, message: Cow::Borrowed("key already exists") };
    let other_server = ApiError { status: 409, message: Cow::Borrowed("key already exists") };
    assert_eq!(other_server, exists, "a server of another version answers the same condition with another status");
    assert_ne!(exists, ApiError { status: 400, message: Cow::Borrowed("key does not exist") });
}

#[test]
fn an_api_error_shows_its_message() {
    let error = ApiError { status: 500, message: Cow::Owned("disk on fire".to_string()) };
    assert_eq!(error.to_string(), "disk on fire");
    assert_eq!(format!("{error}"), "disk on fire");
}