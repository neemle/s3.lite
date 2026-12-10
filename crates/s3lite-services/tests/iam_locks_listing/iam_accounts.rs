//! Service accounts and temporary (STS) credentials: creation and its refusals, editing, listing, the decisions taken for
//! them, revocation, and what happens to them when their parent goes.
use crate::common::{READ_DATA_POLICY, WRITE_DATA_POLICY, ctx, get_object, policy_of, put_object, text, user_request};
use crate::server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use s3lite_services::cmd::sigv4_verify::check_claims_from_token;
use s3lite_services::cmd::*;
use s3lite_services::internal::auth;
use s3lite_services::pkg::policy;
use s3lite_time::Timestamp;
use std::time::Duration;

mod service_and_temporary_accounts;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

fn user_key(name: &str) -> MappedPolicyKey<'_> {
    MappedPolicyKey { name, user_type: REG_USER, is_group: false }
}

async fn server_with_alice(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    let iam = server.iam();
    iam.set_policy(&ctx(), "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    iam.set_policy(&ctx(), "write-data", policy_of(WRITE_DATA_POLICY)).await.unwrap();
    iam.create_user(&ctx(), "alice", user_request("alice-secret-key")).await.unwrap();
    iam.policy_db_set(&ctx(), user_key("alice"), "read-data").await.unwrap();
    server
}

/// The credentials of an account as the cache of IAM keeps them: with the claims of their session token.
async fn cached(iam: &IAMSys, credentials: &auth::Credentials) -> auth::Credentials {
    iam.check_key(&ctx(), &credentials.access_key).await.unwrap().0.credentials
}

/// The arguments of a request signed by `credentials`: the claims are those of its session token, as the request
/// authentication reads them.
async fn signed_request(server: &TestServer, credentials: &auth::Credentials, mut args: policy::Args) -> policy::Args {
    let credentials = &cached(&server.iam(), credentials).await;
    // a service account never sends its token: the server reads the one it stored
    let token = if credentials.is_service_account() { "" } else { credentials.session_token.as_str() };
    let (claims, outcome) = check_claims_from_token(&AuthCtx::of(server.app), &ctx(), token, credentials);
    assert!(outcome == ERR_NONE, "the session token is accepted");
    args.account_name = credentials.access_key.clone();
    args.claims = claims.expect("claims");
    args
}

fn in_hours(hours: u64) -> Option<Timestamp> {
    Some(Timestamp::now() + Duration::from_secs(hours * 3600))
}

/// A temporary credential of `parent` valid for an hour, signed with the secret key of the root user.
pub fn temporary_credentials(parent: &str, extra: &[(&str, serde_json::Value)]) -> auth::Credentials {
    let mut claims = serde_json::Map::new();
    claims.insert("exp".to_string(), serde_json::json!((Timestamp::now() + Duration::from_secs(3600)).unix()));
    claims.insert("parent".to_string(), serde_json::json!(parent));
    for (name, value) in extra {
        claims.insert(name.to_string(), value.clone());
    }
    let mut credentials = auth::get_new_credentials_with_metadata(&mut claims, ROOT_SECRET_KEY).unwrap();
    credentials.parent_user = parent.to_string();
    credentials
}
