use super::*;
use std::time::{Duration, SystemTime};

#[test]
fn the_known_members_of_a_payload_fill_their_fields_and_the_rest_are_ignored() {
    let mut claims = StandardClaims::default();
    claims
        .unmarshal_json(br#"{"accessKey":"s3literoot","aud":"audience","exp":1700000000,"iat":1600000000,"iss":"issuer","nbf":1500000000,"sub":"subject","whatever":{"is":"ignored"}}"#)
        .unwrap();
    assert_eq!(claims.access_key, "s3literoot");
    assert_eq!(claims.standard_claims.audience, "audience");
    assert_eq!(claims.standard_claims.expires_at, 1_700_000_000);
    assert_eq!(claims.standard_claims.issued_at, 1_600_000_000);
    assert_eq!(claims.standard_claims.issuer, "issuer");
    assert_eq!(claims.standard_claims.not_before, 1_500_000_000);
    assert_eq!(claims.standard_claims.subject, "subject");
}

#[test]
fn a_member_of_the_wrong_kind_is_refused_with_the_name_of_its_field() {
    let cases: Vec<(&[u8], &str)> = vec![
        (br#"{"accessKey":1}"#, "accessKey: Expected string"),
        (br#"{"aud":1}"#, "aud: Expected string"),
        (br#"{"exp":"later"}"#, "exp: Expected number"),
        (br#"{"iat":"later"}"#, "exp: Expected number"),
        (br#"{"iss":1}"#, "iss: Expected string"),
        (br#"{"nbf":true}"#, "nbf: Expected number"),
        (br#"{"sub":null}"#, "sub: Expected string"),
    ];
    for (payload, expected) in cases {
        let mut claims = StandardClaims::default();
        let error = claims.unmarshal_json(payload).unwrap_err();
        assert_eq!(error.to_string(), expected, "as in the reference, a bad iat is reported as exp: {payload:?}");
    }
}

#[test]
fn a_payload_that_is_not_an_object_is_not_a_token() {
    let mut claims = StandardClaims::default();
    assert_eq!(claims.unmarshal_json(b"[1,2]").unwrap_err().to_string(), "Value is not an object");
    assert!(claims.unmarshal_json(b"{").is_err(), "a truncated payload is refused");
}

#[test]
fn an_expiry_is_written_as_the_whole_seconds_since_the_epoch() {
    let mut claims = StandardClaims::default();
    claims.set_expiry(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    assert_eq!(claims.standard_claims.expires_at, 1_700_000_000);

    let mut before_epoch = StandardClaims::default();
    before_epoch.set_expiry(SystemTime::UNIX_EPOCH - Duration::from_secs(30));
    assert_eq!(before_epoch.standard_claims.expires_at, -30, "an instant behind the epoch is a negative expiry");
}

#[test]
fn the_access_key_is_also_written_as_the_subject() {
    let mut claims = StandardClaims::default();
    claims.set_access_key("s3literoot");
    assert_eq!(claims.access_key, "s3literoot");
    assert_eq!(claims.standard_claims.subject, "s3literoot");
}

#[test]
fn a_standard_claims_set_is_valid_with_either_of_the_two_names_for_the_account() {
    let mut claims = StandardClaims::default();
    claims.set_access_key("s3literoot");
    assert!(claims.valid().is_ok());

    let subject_only = StandardClaims { standard_claims: base_claims::StandardClaims { subject: "s3literoot".to_string(), ..Default::default() }, ..Default::default() };
    assert!(subject_only.valid().is_ok(), "a token that carries only sub names the account just as well");

    let nobody = StandardClaims { standard_claims: base_claims::StandardClaims { issuer: "issuer".to_string(), ..Default::default() }, ..Default::default() };
    let error = nobody.valid().unwrap_err();
    let validation = error.downcast_ref::<base_claims::ValidationError>().unwrap();
    assert_eq!(validation.text, "accessKey/sub missing");
    assert_ne!(validation.errors & base_claims::VALIDATION_ERROR_CLAIMS_INVALID, 0);

    let expired = StandardClaims { access_key: "s3literoot".to_string(), standard_claims: base_claims::StandardClaims { expires_at: 1, ..Default::default() }, ..Default::default() };
    assert_eq!(expired.valid().unwrap_err().downcast_ref::<base_claims::ValidationError>().unwrap().text, "Token is expired", "the time claims are checked first");
}