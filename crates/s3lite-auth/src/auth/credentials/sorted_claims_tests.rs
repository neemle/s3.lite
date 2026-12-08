use super::*;
use crate::auth::credentials::jwt_sign_with_access_key;

fn claims(pairs: &[(&str, serde_json::Value)]) -> serde_json::Map<String, serde_json::Value> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

#[test]
fn the_claims_of_a_token_are_written_with_their_keys_sorted_at_every_level() {
    let nested = serde_json::json!({"zeta": {"b": 1, "a": 2}, "alpha": [{"y": 1, "x": 2}]});
    let sorted = sorted_claims(&claims(&[("zeta", nested.clone()), ("alpha", serde_json::json!([1, 2]))]));
    let keys: Vec<&String> = sorted.keys().collect();
    assert_eq!(keys, vec!["alpha", "zeta"], "a map is marshalled with its keys sorted, and the token has to byte-match it");

    let deep = sorted_claims(&claims(&[("outer", nested)]));
    let outer = deep["outer"].as_object().unwrap();
    assert_eq!(outer.keys().collect::<Vec<_>>(), vec!["alpha", "zeta"], "the objects inside an array are sorted too");
    assert_eq!(outer["zeta"].as_object().unwrap().keys().collect::<Vec<_>>(), vec!["a", "b"], "and the objects inside those");
}

#[test]
fn credentials_of_given_keys_come_back_enabled_and_without_an_expiry() {
    let cred = create_credentials("s3literoot", "s3literoot").unwrap();
    assert_eq!(cred.access_key, "s3literoot");
    assert_eq!(cred.secret_key, "s3literoot");
    assert_eq!(cred.status, ACCOUNT_ON);
    assert_eq!(cred.expiration, time_sentinel(), "a credential made from keys is not a session, and the sentinel says so");

    assert!(create_credentials("ab", "s3literoot").is_err(), "an access key below three characters is refused");
    assert!(create_credentials("s3literoot", "short").is_err(), "a secret key below eight characters is refused");
}

#[test]
fn a_token_is_read_back_only_with_the_secret_that_signed_it() {
    let mut claims_map = claims(&[("exp", serde_json::Value::from(2_000_000_000i64))]);
    let token = jwt_sign_with_access_key("s3literoot", &mut claims_map, "temp-secret");

    let read = extract_claims(&token, "temp-secret").unwrap();
    assert_eq!(read.access_key, "s3literoot", "the access key the token was signed for is read out of it");
    assert_eq!(read.lookup("exp"), ("".to_string(), false), "a number claim is not text, so Lookup does not report it");

    assert!(extract_claims(&token, "another-secret").is_err(), "a token signed by someone else is not a session");
}

#[test]
fn an_empty_token_or_an_empty_secret_is_an_argument_error() {
    assert_eq!(extract_claims("", "secret").unwrap_err().to_string(), "invalid argument");
    assert_eq!(extract_claims("a.b.c", "").unwrap_err().to_string(), "invalid argument");
    assert!(extract_claims("not-a-token", "secret").is_err(), "three parts are what a token is");
}
