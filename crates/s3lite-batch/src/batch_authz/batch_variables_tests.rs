//! Which conditions of a policy a batch job cannot answer for itself: the ones that hold a variable it does not supply.
#![warn(unused_must_use)]
use super::*;
use base64::Engine as _;

fn supplied(keys: &[&str]) -> HashMap<String, bool> {
    keys.iter().map(|key| (key.to_string(), true)).collect()
}

#[test]
fn a_body_that_is_not_a_condition_map_is_treated_as_one_that_needs_a_request() {
    assert!(batch_conditions_need_variables(b"not json at all", &HashMap::new()));
    assert!(batch_conditions_need_variables(br#"{"StringEquals":"aws:username"}"#, &HashMap::new()));
    assert!(!batch_conditions_need_variables(br#"{}"#, &HashMap::new()), "a policy without conditions needs nothing");
}

#[test]
fn a_string_condition_holding_a_variable_the_job_does_not_supply_needs_a_request() {
    let data = br#"{"StringEquals":{"aws:username":["${aws:username}"]}}"#;
    assert!(batch_conditions_need_variables(data, &HashMap::new()), "the job has no username to substitute");
    assert!(!batch_conditions_need_variables(data, &supplied(&["aws:username"])), "the job supplies the username of its own walk");
}

#[test]
fn a_quantifier_or_an_if_exists_suffix_of_an_operator_still_compares_strings() {
    for operator in ["ForAnyValue:StringEquals", "ForAllValues:StringLike", "StringEqualsIfExists", "ForAnyValue:StringNotEqualsIfExists"] {
        let data = r#"{"OP":{"aws:username":["${aws:username}"]}}"#.replace("OP", operator).into_bytes();
        assert!(batch_conditions_need_variables(&data, &HashMap::new()), "{operator} compares strings");
        assert!(!batch_conditions_need_variables(&data, &supplied(&["aws:username"])), "{operator} is answered when the key is supplied");
    }
}

#[test]
fn an_operator_that_does_not_compare_strings_is_never_substituted() {
    let data = br#"{"NumericEquals":{"s3:versionid":["${aws:username}"]}}"#;
    assert!(!batch_conditions_need_variables(data, &HashMap::new()), "a number is not a variable the job could fill");
}

#[test]
fn a_binary_equals_value_is_decoded_before_its_variables_are_looked_for() {
    let encoded = base64::engine::general_purpose::STANDARD.encode("${aws:username}");
    let data = r#"{"BinaryEquals":{"s3:versionid":["ENC"]}}"#.replace("ENC", &encoded).into_bytes();
    assert!(batch_conditions_need_variables(&data, &HashMap::new()), "the decoded value holds the variable");
    assert!(!batch_conditions_need_variables(&data, &supplied(&["aws:username"])), "the same value is answered when the key is supplied");

    let broken = br#"{"BinaryEquals":{"s3:versionid":["not base64 at all!!"]}}"#;
    assert!(batch_conditions_need_variables(broken, &HashMap::new()), "a value the evaluator cannot decode is not a value the job can answer");
}

#[test]
fn a_value_that_is_not_text_cannot_be_substituted() {
    let data = br#"{"StringEquals":{"s3:versionid":[7]}}"#;
    assert!(batch_conditions_need_variables(data, &HashMap::new()));
}

#[test]
fn a_variable_that_is_no_condition_key_is_left_in_the_policy() {
    let data = br#"{"StringEquals":{"aws:username":["${notakey}"]}}"#;
    assert!(!batch_conditions_need_variables(data, &HashMap::new()), "an unsupported variable stays literal, as in Resource.Match");
}

#[test]
fn the_claims_of_a_verified_token_are_always_supplied() {
    let data = br#"{"StringEquals":{"ldap:username":["${ldap:username}"]}}"#;
    assert!(!batch_conditions_need_variables(data, &HashMap::new()), "a claim of the submitter token is there without the job supplying it");
}