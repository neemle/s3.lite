//! Shared builders of the integration tests.
use s3lite_policy::domain::policy::condition::{Function, Key, Value, new_boolean_func, new_value_set};
use s3lite_policy::domain::policy::{Action, Args, Policy, ResourceSet, new_resource, parse_config};
use std::collections::HashMap;

/// Request condition values from `(key, values)` pairs.
pub fn cv(pairs: &[(&str, &[&str])]) -> HashMap<String, Vec<String>> {
    pairs.iter().map(|(k, pair)| (k.to_string(), pair.iter().map(std::string::ToString::to_string).collect())).collect()
}

/// Arguments of a request without conditions, claims or ownership.
pub fn args(action: Action, bucket: &str, object: &str) -> Args {
    Args { action: action, bucket_name: bucket.to_string(), object_name: object.to_string(), ..Default::default() }
}

/// Arguments of a request carrying condition values.
pub fn args_cv(action: Action, bucket: &str, object: &str, conditions: HashMap<String, Vec<String>>) -> Args {
    Args { condition_values: conditions, ..args(action, bucket, object) }
}

/// Parses and validates a policy document; panics with the error text when it is rejected.
pub fn policy(json: &str) -> Policy {
    parse_config(json.as_bytes()).unwrap_or_else(|error| panic!("policy rejected: {error}\n{json}"))
}

/// The error text of a rejected policy document.
pub fn reject(json: &str) -> String {
    match parse_config(json.as_bytes()) {
        Ok(_) => panic!("policy accepted: {json}"),
        Err(error) => error.to_string(),
    }
}

/// One statement decoded from its JSON body (no validation).
pub fn statement(body: &str) -> s3lite_policy::domain::policy::Statement {
    let doc = format!("{{\"Version\":\"2012-10-17\",\"Statement\":[{body}]}}");
    let test_unmarshal_json = Policy::unmarshal_json(doc.as_bytes()).unwrap_or_else(|error| panic!("statement rejected: {error}\n{body}"));
    test_unmarshal_json.statements.into_iter().next().expect("one statement")
}

/// The validation error of the statement `body` (panics when it is valid).
pub fn invalid(body: &str) -> String {
    match statement(body).ensure_valid() {
        Ok(()) => panic!("statement accepted: {body}"),
        Err(error) => error.to_string(),
    }
}

/// A resource set from resource patterns.
pub fn resource_strings(patterns: &[&str]) -> ResourceSet {
    ResourceSet(patterns.iter().map(|pattern| new_resource(pattern)).collect())
}

/// A Bool condition function with one boolean value.
pub fn bool_func(key: Key, value: bool) -> Result<Function, String> {
    new_boolean_func(key, &new_value_set([Value::Bool(value)]), "")
}
