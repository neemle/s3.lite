//! Batch jobs: the identity a job acts as and what it may do, the expire and key rotation jobs, the progress records of jobs
//! and their metrics.
mod prelude;
mod common;
mod submitter;
mod principal;
mod plugin_authz;
mod authorize_policies;
mod start_authorized;
mod expire_filters;
mod expire_jobs;
mod rotate_jobs;
mod job_requests;
mod job_info;
mod job_pool;
mod tail_iam_sweep;
mod tail_pool;
mod tail_principal;
mod store_faults;
mod job_metrics;
mod admin_request;
mod corner_cases;
mod last_gaps;
mod bucket_names;
