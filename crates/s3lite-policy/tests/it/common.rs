//! Shared builders of the integration tests.
use s3lite_policy::domain::policy::{Action, Args, Policy, ParseConfig};
use std::collections::HashMap;

/// Request condition values from `(key, values)` pairs.
pub fn cv(pairs: &[(&str, &[&str])]) -> HashMap<String, Vec<String>> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.iter().map(std::string::ToString::to_string).collect())).collect()
}

/// Arguments of a request without conditions, claims or ownership.
pub fn args(action: Action, bucket: &str, object: &str) -> Args {
    Args { Action: action, BucketName: bucket.to_string(), ObjectName: object.to_string(), ..Default::default() }
}

/// Arguments of a request carrying condition values.
pub fn args_cv(action: Action, bucket: &str, object: &str, conditions: HashMap<String, Vec<String>>) -> Args {
    Args { ConditionValues: conditions, ..args(action, bucket, object) }
}

/// Parses and validates a policy document; panics with the error text when it is rejected.
pub fn policy(json: &str) -> Policy {
    ParseConfig(json.as_bytes()).unwrap_or_else(|e| panic!("policy rejected: {e}\n{json}"))
}

/// The error text of a rejected policy document.
pub fn reject(json: &str) -> String {
    match ParseConfig(json.as_bytes()) {
        Ok(_) => panic!("policy accepted: {json}"),
        Err(e) => e.to_string(),
    }
}

/// One statement decoded from its JSON body (no validation).
pub fn statement(body: &str) -> s3lite_policy::domain::policy::Statement {
    let doc = format!("{{\"Version\":\"2012-10-17\",\"Statement\":[{body}]}}");
    let p = Policy::UnmarshalJSON(doc.as_bytes()).unwrap_or_else(|e| panic!("statement rejected: {e}\n{body}"));
    p.Statements.into_iter().next().expect("one statement")
}

/// The validation error of the statement `body` (panics when it is valid).
pub fn invalid(body: &str) -> String {
    match statement(body).Validate() {
        Ok(()) => panic!("statement accepted: {body}"),
        Err(e) => e.to_string(),
    }
}
