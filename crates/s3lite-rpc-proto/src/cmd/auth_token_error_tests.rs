//! The credential answers a peer gets back: the client maps the text of the answer to a variant, so every text of
//! the table must be unique and must map back.
use super::*;
use s3lite_errkit::WireCode as _;

#[test]
fn the_credential_texts_are_the_answers_a_reference_peer_sends() {
    assert_eq!(AuthTokenError::InvalidAccessKeyID.to_string(), "The access key ID you provided does not exist in our records");
    assert_eq!(AuthTokenError::AccessKeyDisabled.to_string(), "The access key you provided is disabled");
    assert_eq!(AuthTokenError::Authentication.to_string(), "Authentication failed, check your access credentials");
    assert_eq!(AuthTokenError::NoAuthToken.to_string(), "JWT token missing");
    assert_eq!(AuthTokenError::SkewedAuthTime.to_string(), "Skewed authentication date/time");
    assert_eq!(AuthTokenError::MalformedAuth.to_string(), "Malformed authentication input");
}

#[test]
fn every_credential_text_maps_back_to_one_variant() {
    assert_eq!(AuthTokenError::ALL.len(), 6);
    for variant in AuthTokenError::ALL {
        assert_eq!(AuthTokenError::from_wire(&variant.to_string()), Some(*variant));
    }
    assert_eq!(AuthTokenError::from_wire("authentication failed"), None);
}