//! The IAM store over states that other nodes, older releases and races leave behind: a derived credential whose parent is
//! gone or disabled, a temporary credential stored among the users, mappings of users that are no more, a group the cache lost,
//! a revocation that arrives while the cache is read.
use crate::common::{READ_DATA_POLICY, ctx, policy_of, user_request};
use crate::flaky_storage::flaky_store;
use crate::memory_etcd::MemoryEtcd;
use crate::scenarios::populate;
use crate::server::TestServer;
use s3lite_services::admin_types::{ACCOUNT_DISABLED, ACCOUNT_ENABLED};
use s3lite_services::cmd::*;
use s3lite_services::internal::auth;
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::{UserIdentity, get_user_identity_path, new_mapped_policy, new_policy_doc};
use std::collections::HashMap;
use std::time::Duration;

mod credential_cache_and_parents;
mod user_types_and_lookups;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

/// A populated node over the object layer and the access key of its temporary credential.
async fn populated(tag: &str) -> (TestServer, std::sync::Arc<IAMSys>, String) {
    let server = TestServer::start(tag).await;
    let iam = server.iam();
    let temporary = populate(&iam).await;
    (server, iam, temporary)
}

fn refused_as_not_allowed<T>(outcome: anyhow::Result<T>) {
    let error = outcome.err().expect("the call is refused");
    assert!(s3lite_errkit::has(&error, &IamError::IAMActionNotAllowed), "{error:#}");
}

fn big_policy() -> s3lite_services::pkg::policy::Policy {
    let resource = "x".repeat(5000);
    policy_of(&format!(r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::data/{resource}"]}}]}}"#))
}

fn ctx_at(at: Timestamp) -> s3lite_ctx::Ctx {
    ctx().with_value(IamReplicationAt(at))
}
