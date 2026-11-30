//! The doubles the batch job unit tests install into the process state: the identity store a submitter is resolved
//! against, the batch policy port the job authorization reads, and the transport a replication job reaches its remote
//! endpoint over. All three are ports this crate already names; neither the real IAM service nor a listener is involved.
#![warn(unused_must_use)]

mod iam;
mod notify;
mod remote;

pub(crate) use iam::{TestBatchPolicies, TestIam, state_with_batch_authz, state_with_policies};
pub(crate) use notify::TestNotify;
pub(crate) use remote::{Asked, Remote, Reply};
