//! PORT OF go-src/cmd/batch-authz.go (1045 lines)

#![warn(unused_must_use)]

mod batch_job_submitter;
mod constants;
mod batch_job_authz_error;
mod batch_job;
mod batch_variables;
mod submitter_resolution;
mod batch_job_submitter_ptr;
mod batch_authz_request;
mod batch_job_principal_impls;
mod batch_job_request_impls;
mod batch_job_info_impls;

pub use batch_job_submitter::BatchJobSubmitter;
pub use constants::{BATCH_AUTHZ_MARKER, BATCH_SERVER_CONDITION_KEYS, ERR_BATCH_JOB_SECTIONS};
pub use batch_job_authz_error::BatchJobAuthzError;
pub use batch_job::{
    batch_context_free, batch_denied_reason, batch_key_supplied, batch_statement_needs_request,
    batch_submitter_binding, batch_submitter_type, batch_unsupplied_variable,
    decode_batch_session_policy, is_batch_job_authz_error, new_batch_job_submitter_with,
};
pub use batch_variables::{batch_conditions_need_variables, batch_statement_may_apply};
pub use batch_job_submitter_ptr::BatchJobSubmitterPtr;
pub use batch_authz_request::BatchAuthzRequest;
pub use crate::batch_job_info::*;

