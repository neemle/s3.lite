//! What a batch job may do: every action of the job is evaluated as the submitter, with its policies and without a request.
#![warn(unused_must_use)]

use super::*;
use anyhow::anyhow;
use crate::batch_authz::constants::BATCH_SUBMITTER_USER;
use crate::pkg::policy::condition;
use s3lite_ctx::Ctx;
use crate::tests::{TestBatchPolicies, TestIam, state_with_batch_authz, state_with_policies};
use crate::{AppState, is_batch_job_authz_error, is_batch_job_unavailable};
use std::sync::Arc;

fn policy_of(document: &str) -> policy::Policy {
    policy::Policy::unmarshal_json(document.as_bytes()).expect("a valid policy document")
}

fn allow_get() -> policy::Policy {
    policy_of(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#)
}

fn deny_get() -> policy::Policy {
    policy_of(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Deny","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#)
}

// A process state whose IAM has loaded and answers for the batch policy port.
fn state(policies: TestBatchPolicies) -> &'static AppState {
    state_with_batch_authz(TestIam::empty_and_ready(), policies)
}

fn user_principal(app: &'static AppState) -> BatchJobPrincipal {
    BatchJobPrincipal {
        auth: Some(AuthCtx::of(app)),
        ctx: Ctx::background(),
        typ: BATCH_SUBMITTER_USER.to_string(),
        access_key: "worker-key".to_string(),
        parent_user: "worker-key".to_string(),
        groups: vec!["readers".to_string()],
        ..Default::default()
    }
}

fn get_request() -> BatchAuthzRequest {
    BatchAuthzRequest { action: policy::GET_OBJECT_ACTION, bucket: "photos".to_string(), object: "a.jpg".to_string(), ..Default::default() }
}

// The arguments authorize() builds for one action, so a test can hand them to authorize_args directly.
fn args_of(principal: &BatchJobPrincipal, request: &BatchAuthzRequest) -> policy::Args {
    policy::Args {
        account_name: principal.access_key.clone(),
        groups: principal.groups.clone(),
        action: request.action,
        bucket_name: request.bucket.clone(),
        object_name: request.object.clone(),
        condition_values: principal.condition_values(request),
        is_owner: principal.owner,
        claims: principal.claims.clone(),
        ..Default::default()
    }
}

struct NoRouteToThePolicyEndpoint;

impl reqwest::dns::Resolve for NoRouteToThePolicyEndpoint {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        assert_eq!(name.as_str(), "authorization.invalid", "the plugin decides over the endpoint its configuration names");
        Box::pin(std::future::ready(Err(std::io::Error::other("the policy endpoint cannot be reached").into())))
    }
}

// The arguments of one action of a job, as the job builds them for a decision.
fn start_args() -> policy::Args {
    policy::Args {
        account_name: "worker-key".to_string(),
        groups: vec!["readers".to_string()],
        action: policy::GET_OBJECT_ACTION,
        bucket_name: "photos".to_string(),
        object_name: "a.jpg".to_string(),
        ..Default::default()
    }
}

#[path = "batch_job_principal_impls_tests/policy_action_tests.rs"]
mod policy_action_tests;
#[path = "batch_job_principal_impls_tests/job_plugin_tests.rs"]
mod job_plugin_tests;
