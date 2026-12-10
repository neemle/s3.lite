//! Who submitted a batch job, and what a policy may decide about it once the request is gone.
#![warn(unused_must_use)]
use super::*;
use anyhow::anyhow;
use crate::tests::{TestBatchPolicies, TestIam, state_with_batch_authz};
use crate::{AppState, UserIdentity, iam_policy_claim_name_sa, is_batch_job_authz_error, is_batch_job_unavailable};
use s3lite_time::Timestamp;

fn supplied_keys(keys: &[&str]) -> HashMap<String, bool> {
    keys.iter().map(|key| (key.to_string(), true)).collect()
}

fn policy_of(document: &str) -> policy::Policy {
    policy::Policy::unmarshal_json(document.as_bytes()).expect("a valid policy document")
}

fn statement_of(document: &str) -> policy::Statement {
    policy_of(document).statements.remove(0)
}

fn object_args() -> policy::Args {
    policy::Args { action: policy::GET_OBJECT_ACTION, account_name: "owner".to_string(), bucket_name: "photos".to_string(), object_name: "a.jpg".to_string(), ..Default::default() }
}

// A statement that may apply to the job but needs the prefix of a listing: request context the job does not have.
const NEEDING_PREFIX: &str = r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"],"Condition":{"StringEquals":{"s3:prefix":"a/"}}}"#;
const PLAIN_ALLOW: &str = r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}"#;
const DENY_NEEDING_PREFIX: &str = r#"{"Effect":"Deny","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"],"Condition":{"StringEquals":{"s3:prefix":"a/"}}}"#;
// A second Allow that needs the prefix of a listing. It differs from NEEDING_PREFIX, so the parsed policy keeps both statements.
const NEEDING_PREFIX_OTHER: &str = r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"],"Condition":{"StringEquals":{"s3:prefix":"b/"}}}"#;

fn policy_of_statements(statements: &[&str]) -> policy::Policy {
    policy_of(&format!(r#"{{"Version":"2012-10-17","Statement":[{}]}}"#, statements.join(",")))
}

#[path = "batch_job_tests/job_needs_tests.rs"]
mod job_needs_tests;
#[path = "batch_job_tests/job_request_tests.rs"]
mod job_request_tests;
