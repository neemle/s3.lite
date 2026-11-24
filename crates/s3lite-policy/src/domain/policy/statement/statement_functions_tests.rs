//! The resource a bucket level request is matched against: with the legacy switch it is `bucket/`, without it an Allow for a sensitive
//! bucket mutation keeps the bare `bucket` (and says so), and the switch is on for the value `on` only.
use super::constants::legacy_match_of;
use super::statement_functions::{build_resource, build_resource_with};
use crate::domain::policy::*;

fn allow_statement() -> Statement {
    let doc = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:PutBucketVersioning"],"Resource":["arn:aws:s3:::b/*"]}]}"#;
    Policy::unmarshal_json(doc).expect("policy").statements.remove(0)
}

fn bucket_level() -> Args {
    Args { action: PUT_BUCKET_VERSIONING_ACTION, bucket_name: "b".into(), ..Default::default() }
}

#[test]
fn a_bucket_level_request_keeps_the_bare_bucket_unless_the_legacy_match_is_on() {
    let statement = allow_statement();
    assert_eq!(build_resource_with(&statement, &bucket_level(), false), ("b".to_string(), true));
    assert_eq!(build_resource_with(&statement, &bucket_level(), true), ("b/".to_string(), false));
}

#[test]
fn the_process_setting_keeps_the_bare_bucket_when_the_environment_does_not_ask_for_the_legacy_match() {
    assert_eq!(build_resource(&allow_statement(), &bucket_level()), ("b".to_string(), true));
}

#[test]
fn the_legacy_match_is_asked_for_by_on_and_by_nothing_else() {
    assert!(legacy_match_of(Some("on".to_string())));
    assert!(!legacy_match_of(Some("off".to_string())));
    assert!(!legacy_match_of(Some("ON".to_string())));
    assert!(!legacy_match_of(None));
}
