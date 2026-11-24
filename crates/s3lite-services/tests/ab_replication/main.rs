//! Batch replication: the validation of job definitions, pulls from and pushes to a remote S3 endpoint (an in-memory S3 on a
//! loopback listener), the filters, retries, refusals and what a job reports.
mod prelude;

mod common;
mod definitions;
mod direct;
mod locked_pull;
mod memory_s3;
mod more;
mod pull;
mod push;
mod tail;
mod validation;
