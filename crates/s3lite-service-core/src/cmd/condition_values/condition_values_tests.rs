use super::*;
use crate::cmd::AuthType::AuthTypeUnknown;

#[test]
fn the_authentication_of_a_request_is_named_by_how_it_carries_its_signature() {
    assert_eq!(authentication_kind(AuthTypePresigned, false), "REST-QUERY-STRING");
    assert_eq!(authentication_kind(AuthTypePresignedV2, false), "REST-QUERY-STRING");
    assert_eq!(authentication_kind(AuthTypeSigned, false), "REST-HEADER");
    assert_eq!(authentication_kind(AuthTypeSignedV2, false), "REST-HEADER");
    assert_eq!(authentication_kind(AuthTypeStreamingSigned, false), "REST-HEADER");
    assert_eq!(authentication_kind(AuthTypePostPolicy, false), "POST");
    assert_eq!(authentication_kind(AuthTypeStreamingUnsignedTrailer, true), "REST-HEADER");
    assert_eq!(authentication_kind(AuthTypeStreamingUnsignedTrailer, false), "");
    assert_eq!(authentication_kind(AuthTypeUnknown, true), "");
}

#[test]
fn the_keys_of_the_object_tags_a_request_is_judged_by_are_internal_and_the_others_are_not() {
    for prefix in INTERNAL_CONDITION_KEY_PREFIXES {
        assert!(is_internal_condition_key(&format!("{prefix}color")), "{prefix}");
    }
    assert!(!is_internal_condition_key("x-amz-meta-color"));
}
