//! The doubles the batch job unit tests install into the process state: the identity store a submitter is resolved
//! against, and the batch policy port the job authorization reads. Both are ports this crate already names; the real IAM
//! service is another crate and is never started here.
#![warn(unused_must_use)]

mod iam;

pub(crate) use iam::{TestBatchPolicies, TestIam, state_with_batch_authz, state_with_policies};
