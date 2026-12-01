use super::*;

#[test]
fn a_package_level_error_is_exactly_its_message() {
    let invalid_key = JwtError("key is invalid");
    assert_eq!(invalid_key.to_string(), "key is invalid");
    assert_eq!(invalid_key, JwtError("key is invalid"));
    assert_ne!(invalid_key, JwtError("signature is invalid"));
    assert!(std::error::Error::source(&invalid_key).is_none(), "these errors wrap nothing");
}