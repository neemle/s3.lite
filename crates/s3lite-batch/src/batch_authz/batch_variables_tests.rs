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

// --- which statements a batch job has to look at at all ---

fn statement_of(statement: &str) -> policy::Statement {
    let document = format!(r#"{{"Version":"2012-10-17","Statement":[{statement}]}}"#);
    policy::Policy::unmarshal_json(document.as_bytes()).expect("a policy document of one statement").statements.into_iter().next().expect("the document has one statement")
}

fn object_args() -> policy::Args {
    policy::Args { bucket_name: "photos".to_string(), object_name: "a.jpg".to_string(), ..Default::default() }
}

#[test]
fn a_statement_of_s3_tables_actions_is_never_ruled_out_by_its_resource() {
    let statement = statement_of(r#"{"Effect":"Allow","Action":["s3tables:*"],"Resource":["arn:aws:s3:::contracts/*"]}"#);
    assert!(batch_statement_may_apply(&statement, &object_args()), "the evaluator can translate a tables action onto the S3 data action, so the job may not skip the statement");
}

#[test]
fn a_statement_about_a_resource_of_another_kind_is_not_matched_against_the_bucket() {
    let statement = statement_of(r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:s3lite:kms:::photos/a.jpg"]}"#);
    assert!(batch_statement_may_apply(&statement, &object_args()), "a key resource is not a bucket path, so the statement stays a candidate for the decision");
}

#[test]
fn a_statement_of_the_same_bucket_applies_and_one_of_another_bucket_does_not() {
    let covering = statement_of(r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}"#);
    assert!(batch_statement_may_apply(&covering, &object_args()), "the object of the job is inside the resource of the statement");

    let other = statement_of(r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::contracts/*"]}"#);
    assert!(!batch_statement_may_apply(&other, &object_args()), "a statement about another bucket cannot say anything about this object");
}

#[test]
fn a_request_without_an_object_is_matched_against_both_forms_of_the_bucket() {
    let bucket_only = policy::Args { bucket_name: "photos".to_string(), ..Default::default() };

    let bucket = statement_of(r#"{"Effect":"Allow","Action":["s3:GetBucketLocation"],"Resource":["arn:aws:s3:::photos"]}"#);
    assert!(batch_statement_may_apply(&bucket, &bucket_only), "the bare bucket is one of the forms a bucket request takes");

    let prefixed = statement_of(r#"{"Effect":"Allow","Action":["s3:GetBucketLocation"],"Resource":["arn:aws:s3:::photos/*"]}"#);
    assert!(batch_statement_may_apply(&prefixed, &bucket_only), "the bucket with a slash is the other form");

    let nested = policy::Args { bucket_name: "photos".to_string(), object_name: "/deep/a.jpg".to_string(), ..Default::default() };
    let objects = statement_of(r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/deep/*"]}"#);
    assert!(batch_statement_may_apply(&objects, &nested), "a leading slash of the object does not double up in the target");
}

#[test]
fn a_statement_that_excludes_the_object_in_its_not_resource_does_not_apply() {
    let excluded = statement_of(r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"],"NotResource":["arn:aws:s3:::photos/a.jpg"]}"#);
    assert!(!batch_statement_may_apply(&excluded, &object_args()), "the object the statement carves out is not covered by it");

    let elsewhere = statement_of(r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"],"NotResource":["arn:aws:s3:::photos/private/*"]}"#);
    assert!(batch_statement_may_apply(&elsewhere, &object_args()), "an exclusion of other objects leaves this one to the statement");
}

#[test]
fn a_statement_that_names_no_resource_applies_to_the_object_of_the_job() {
    let no_resource = statement_of(r#"{"Effect":"Allow","Action":["s3:GetObject"]}"#);
    assert!(batch_statement_may_apply(&no_resource, &object_args()), "a statement without a Resource is not limited to one bucket");

    let carved_out = statement_of(r#"{"Effect":"Allow","Action":["s3:GetObject"],"NotResource":["arn:aws:s3:::photos/a.jpg"]}"#);
    assert!(!batch_statement_may_apply(&carved_out, &object_args()), "its NotResource still carves this very object out");
}
