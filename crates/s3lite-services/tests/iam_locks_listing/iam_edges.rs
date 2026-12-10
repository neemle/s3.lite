//! What IAM decides and answers when what it reads is damaged, absent or not there yet: policies that cannot be combined,
//! mappings that cannot be read, credentials that carry their policies in their claims, and a system without a store.
use crate::common::{READ_DATA_POLICY, ctx, get_object, policy_of, text, user_request};
use crate::iam_accounts::temporary_credentials;
use crate::iam_damage::store_record;
use crate::server::{ROOT_ACCESS_KEY, TestServer};
use s3lite_services::admin_types;
use s3lite_services::cmd::*;
use s3lite_services::internal::auth;
use s3lite_services::pkg::policy;
use std::sync::Arc;

mod policy_sets_and_decisions;
mod derived_credentials_and_batch_jobs;

fn user_key(name: &str) -> MappedPolicyKey<'_> {
    MappedPolicyKey { name, user_type: REG_USER, is_group: false }
}

fn claims_of(list: &[(&str, serde_json::Value)]) -> std::collections::HashMap<String, serde_json::Value> {
    list.iter().map(|(name, value)| (name.to_string(), value.clone())).collect()
}

/// The user is mapped to the policy by a record in the storage (the policy need not exist), which the node loads.
async fn map_user(server: &TestServer, user: &str, policy_name: &str) {
    let record = format!(r#"{{"version":1,"policy":"{policy_name}"}}"#);
    store_record(server, &format!("config/iam/policydb/users/{user}.json"), record.as_bytes()).await;
    server.iam().load_policy_mapping(&ctx(), user, REG_USER, false).await.unwrap();
}

/// A server with the policy `read-data` and users mapped to a policy that is not there (ghost) and to one that cannot be read.
async fn server_with_unusable_policies(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    let iam = server.iam();
    let ctx = ctx();
    iam.set_policy(&ctx, "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    store_record(&server, "config/iam/policies/broken/policy.json", b"{not json").await;
    for (user, mapped) in [("ghost-user", "ghost"), ("broken-user", "broken")] {
        iam.create_user(&ctx, user, user_request("a-secret-key-1234")).await.unwrap();
        map_user(&server, user, mapped).await;
    }
    server
}

fn head_of_request() -> ReqHead {
    let mut headers = ::http::HeaderMap::new();
    headers.insert(::http::header::HOST, "127.0.0.1:9000".parse().unwrap());
    ReqHead::new(&::http::Method::GET, &"/bucket/key".parse::<::http::Uri>().unwrap(), &headers, "10.0.0.1:1234", false)
}
