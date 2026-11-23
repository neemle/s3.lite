//! Authorization of a request: who may do what to which bucket and object, for the owner, for IAM users, for anonymous
//! callers under a bucket policy, per version, and the checks that look for an explicit deny or for a possible grant.

mod policy_judged;
mod replication_delete;
mod tap;

use policy_judged::{allow_policy, set_bucket_policy};
