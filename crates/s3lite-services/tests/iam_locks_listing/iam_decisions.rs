//! The decisions IAM takes for service accounts and temporary credentials from the claims of their tokens: a token that
//! lacks what the decision needs is refused, a role grants the policy of the role, and a session policy only narrows.
use crate::common::{READ_DATA_POLICY, ctx, get_object, policy_of, put_object, user_request};
use crate::server::TestServer;
use s3lite_crypto::internal::crypto::Type;
use s3lite_ports::hubs::iam::{
    PolicyAdministration, PolicyAssignment, RequestAuthorizer, ServiceAccountAdministration,
    TemporaryCredentials, UserAdministration,
};
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::{BucketPolicyQueries, iam, service};
use s3lite_service_core::cmd::iam_support::{
    SESSION_POLICY_NAME_EXTRACTED, is_allowed_by_session_policy,
    is_allowed_by_session_policy_for_service_account,
};
use s3lite_service_core::cmd::request_auth_types::account;
use s3lite_types::cmd::HTTPRangeSpecMethods;
use s3lite_types::reloc::iam::{NewServiceAccountOpts, REG_USER};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::pkg::policy;
use serde_json::{Value, json};
use std::collections::HashMap;

const SESSION_POLICY_ONLY_PUBLIC: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::data/public/*"]}]}"#;
const SERVICE_ACCOUNT_POLICY_CLAIM: &str = "sa-policy";

type Claims = Vec<(String, Value)>;

async fn server_with_alice(tag: &str) -> (TestServer, String) {
    let server = TestServer::start(tag).await;
    let iam = server.iam();
    iam.set_policy(&ctx(), "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    iam.create_user(&ctx(), "alice", user_request("alice-secret-key")).await.unwrap();
    iam.policy_db_set(&ctx(), MappedPolicyKey { name: "alice", user_type: REG_USER, is_group: false }, "read-data").await.unwrap();
    let (account, _) = iam.new_service_account(&ctx(), "alice", Vec::new(), NewServiceAccountOpts::default()).await.unwrap();
    (server, account.access_key)
}

fn with_claims(mut args: policy::Args, claims: &Claims) -> policy::Args {
    args.claims = claims.iter().cloned().collect::<HashMap<_, _>>();
    args
}

fn claim(name: &str, value: Value) -> (String, Value) {
    (name.to_string(), value)
}

fn service_claims(policy_type: Value, extracted_session_policy: Option<Value>) -> Claims {
    let mut claims = vec![claim("parent", json!("alice")), claim(SERVICE_ACCOUNT_POLICY_CLAIM, policy_type)];
    if let Some(extracted) = extracted_session_policy {
        claims.push(claim(SESSION_POLICY_NAME_EXTRACTED.as_str(), extracted));
    }
    claims
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_token_that_lacks_what_the_decision_needs_is_refused() {
    let (server, account) = server_with_alice("decisions-svc").await;
    let iam = server.iam();
    let ask = |claims: Claims| {
        let iam = iam.clone();
        let args = with_claims(get_object(&account, "data", "public/x"), &claims);
        async move { iam.is_allowed(args).await }
    };

    assert!(ask(service_claims(json!("inherited-policy"), None)).await, "the parent may read");
    assert!(!ask(vec![claim("parent", json!("alice"))]).await, "no policy type claim");
    assert!(!ask(vec![claim(SERVICE_ACCOUNT_POLICY_CLAIM, json!("inherited-policy"))]).await, "no parent claim");
    assert!(!ask(vec![claim("parent", json!("mallory")), claim(SERVICE_ACCOUNT_POLICY_CLAIM, json!("inherited-policy"))]).await, "another parent");
    assert!(!ask(vec![claim("parent", json!(5)), claim(SERVICE_ACCOUNT_POLICY_CLAIM, json!("inherited-policy"))]).await, "a parent that is no string");
    assert!(!ask(service_claims(json!(7), None)).await, "a policy type that is no string");

    let embedded = json!("embedded-policy");
    assert!(ask(service_claims(embedded.clone(), None)).await, "no session policy: the parent decides");
    assert!(ask(service_claims(embedded.clone(), Some(json!(SESSION_POLICY_ONLY_PUBLIC)))).await, "the session policy allows");
    let narrow = json!(SESSION_POLICY_ONLY_PUBLIC.replace("public/", "private/"));
    assert!(!ask(service_claims(embedded.clone(), Some(narrow))).await, "the session policy does not allow");
    assert!(!ask(service_claims(embedded.clone(), Some(json!(5)))).await, "a session policy that is no string");
    assert!(!ask(service_claims(embedded.clone(), Some(json!("not a policy")))).await, "a session policy that does not parse");
    assert!(ask(service_claims(embedded.clone(), Some(json!("{}")))).await, "an empty session policy means: inherit");
}

#[test]
fn a_session_policy_claim_is_judged_by_the_kind_of_account_that_carries_it() {
    let args = |extracted: Option<Value>| {
        let claims: Claims = extracted.map(|value| claim(SESSION_POLICY_NAME_EXTRACTED.as_str(), value)).into_iter().collect();
        with_claims(get_object("who", "data", "public/x"), &claims)
    };
    assert_eq!(is_allowed_by_session_policy(&args(None)), (false, false));
    assert_eq!(is_allowed_by_session_policy(&args(Some(json!(5)))), (true, false));
    assert_eq!(is_allowed_by_session_policy(&args(Some(json!("garbage")))), (true, false));
    assert_eq!(is_allowed_by_session_policy(&args(Some(json!(SESSION_POLICY_ONLY_PUBLIC)))), (true, true));
    let versionless = SESSION_POLICY_ONLY_PUBLIC.replace(r#""Version":"2012-10-17","#, "");
    assert_eq!(is_allowed_by_session_policy(&args(Some(json!(versionless)))), (true, false), "a temporary credential needs a versioned policy");
    assert_eq!(is_allowed_by_session_policy_for_service_account(&args(None)), (false, false));
    assert_eq!(is_allowed_by_session_policy_for_service_account(&args(Some(json!(SESSION_POLICY_ONLY_PUBLIC)))), (true, true));
    assert_eq!(is_allowed_by_session_policy_for_service_account(&args(Some(json!("{}")))), (false, false));
    assert_eq!(is_allowed_by_session_policy_for_service_account(&args(Some(json!(versionless)))), (true, true), "a service account may do without the version");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_role_decides_for_the_credentials_that_name_it() {
    let (server, account) = server_with_alice("decisions-role").await;
    let iam = server.iam();
    let role = s3lite_services::internal::arn::new_iam_role_arn("reader", "us-east-1").unwrap();
    iam.roles_map.write().insert(role.clone(), "read-data".to_string());
    let unknown = s3lite_services::internal::arn::new_iam_role_arn("stranger", "us-east-1").unwrap();

    let service = |role: &str, action: policy::Args| {
        let mut claims = service_claims(json!("inherited-policy"), None);
        claims.push(claim("roleArn", json!(role)));
        with_claims(action, &claims)
    };
    assert!(iam.is_allowed(service(&role.string(), get_object(&account, "data", "x"))).await, "the policy of the role");
    assert!(!iam.is_allowed(service(&role.string(), put_object(&account, "data", "x"))).await);
    assert!(!iam.is_allowed(service(&unknown.string(), get_object(&account, "data", "x"))).await, "a role nobody mapped");
    assert!(!iam.is_allowed(service("not an arn", get_object(&account, "data", "x"))).await, "a role ARN that does not parse");

    // a temporary credential of a virtual parent that carries the role
    let temporary = crate::iam_accounts::temporary_credentials("virtual-parent", &[("roleArn", json!(role.string()))]);
    iam.set_temp_user(&ctx(), &temporary.access_key, temporary.clone(), "").await.unwrap();
    let with_role = |role: String| with_claims(get_object(&temporary.access_key, "data", "x"), &vec![claim("roleArn", json!(role)), claim("parent", json!("virtual-parent"))]);
    assert!(iam.is_allowed(with_role(role.string())).await);
    assert!(!iam.is_allowed(with_role(unknown.string())).await);
    assert!(!iam.is_allowed(with_claims(get_object(&temporary.access_key, "data", "x"), &vec![claim("parent", json!("virtual-parent"))])).await, "no policy anywhere");
}
