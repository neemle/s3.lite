use super::*;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}

fn validation(error: &anyhow::Error) -> &base_claims::ValidationError {
    error.downcast_ref::<base_claims::ValidationError>().unwrap()
}

#[test]
fn a_claim_can_be_set_read_and_removed_again() {
    let mut claims = MapClaims::default();
    claims.set("policy", serde_json::Value::from("readonly"));
    assert_eq!(claims.lookup("policy"), ("readonly".to_string(), true));

    claims.delete("policy");
    assert_eq!(claims.lookup("policy"), (String::new(), false), "a key that is not there reads as absent");
    claims.delete("never there");

    claims.set("exp", serde_json::Value::from(1_700_000_000i64));
    assert_eq!(claims.lookup("exp"), (String::new(), false), "Lookup reports text claims only; a number is found but not reported");
}

#[test]
fn an_expiry_is_written_as_the_whole_seconds_since_the_epoch() {
    let mut claims = MapClaims::default();
    claims.set_expiry(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    assert_eq!(claims.map()["exp"], serde_json::Value::from(1_700_000_000i64));

    let mut before_epoch = MapClaims::default();
    before_epoch.set_expiry(SystemTime::UNIX_EPOCH - Duration::from_secs(10));
    assert_eq!(before_epoch.map()["exp"], serde_json::Value::from(-10i64), "an instant behind the epoch is a negative expiry");
}

#[test]
fn the_access_key_setter_writes_the_two_claim_names_and_nothing_else() {
    let mut claims = MapClaims::default();
    claims.set_access_key("s3literoot");
    assert_eq!(claims.map()["sub"], serde_json::Value::from("s3literoot"));
    assert_eq!(claims.map()["accessKey"], serde_json::Value::from("s3literoot"));
    assert_eq!(claims.access_key, "", "as in the reference, the setter touches the claims only; the field is filled by the parser that reads a token");
}

#[test]
fn a_map_claims_set_is_valid_only_with_a_resolved_access_key_and_a_live_expiry() {
    let mut claims = MapClaims::default();
    claims.set_access_key("s3literoot");
    let error = claims.valid().unwrap_err();
    assert_eq!(validation(&error).text, "accessKey/sub missing", "a claims object that was never parsed has no resolved account name");
    assert_ne!(validation(&error).errors & base_claims::VALIDATION_ERROR_CLAIMS_INVALID, 0);

    claims.access_key = "s3literoot".to_string();
    assert!(claims.valid().is_ok(), "an account name and no time claim is a permanent credential");

    let mut expired = MapClaims::default();
    expired.access_key = "s3literoot".to_string();
    expired.set("exp", serde_json::Value::from(now() - 10));
    assert_eq!(validation(&expired.valid().unwrap_err()).text, "Token is expired", "the time claims are checked before the account name");
}

#[test]
fn the_json_of_map_claims_is_the_underlying_map() {
    let mut claims = MapClaims::default();
    claims.set_access_key("s3literoot");
    claims.set("exp", serde_json::Value::from(1_700_000_000i64));
    let json = String::from_utf8(claims.marshal_json().unwrap()).unwrap();
    assert_eq!(json, r#"{"sub":"s3literoot","accessKey":"s3literoot","exp":1700000000}"#, "the flattened map is what is marshalled, in the order its keys were set");

    let empty = MapClaims::default();
    assert_eq!(String::from_utf8(empty.marshal_json().unwrap()).unwrap(), "{}");
}