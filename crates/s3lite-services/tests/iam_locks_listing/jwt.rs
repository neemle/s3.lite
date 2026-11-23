//! The bearer tokens of the server: the inter-node token, the cached token handed to the grid, and the metrics tokens that
//! Prometheus presents (signed with the secret key of a user, checked against IAM and its policies).
use crate::common::{ctx, policy_of, user_request};
use crate::server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use ::http::{HeaderMap, HeaderValue, Method, Uri};
use s3lite_config_svc::{ApplyArgs, ConfigApplier};
use s3lite_metrics::metrics::metrics_authorize;
use s3lite_ports::hubs::iam::{PolicyAdministration, PolicyAssignment, ServiceAccountAdministration, UserAdministration};
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_request_auth::jwt::{authenticate_node, bearer_token};
use s3lite_s3client::pkg::credentials;
use s3lite_service_core::cmd::{AuthCtx, BucketMetadataRegistry, iam};
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_service_core::cmd::hub_ports::{ApiRequestLimits, IamPeerBroadcast};
use s3lite_service_core::cmd::request_auth_types::new_cached_auth_token;
use s3lite_service_core::internal::config;
use s3lite_types::reloc::iam::{NewServiceAccountOpts, REG_USER};
use s3lite_types::reloc::usage_cache::LegacyUsageCache;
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
use s3lite_services::internal::auth;
use s3lite_time::Timestamp;
use std::time::Duration;

const PROMETHEUS_POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["admin:Prometheus"]}]}"#;

fn request_with(headers: &[(&'static str, String)]) -> ReqHead {
    let mut map = HeaderMap::new();
    map.insert("host", HeaderValue::from_static("127.0.0.1:9000"));
    for (name, value) in headers {
        map.append(*name, HeaderValue::from_str(value).unwrap());
    }
    ReqHead::new(&Method::GET, &"/minio/v2/metrics/cluster".parse::<Uri>().unwrap(), &map, "10.1.2.3:4567", false)
}

fn bearer(token: &str) -> ReqHead {
    request_with(&[("authorization", format!("Bearer {token}"))])
}

/// A metrics token the way `mc admin prometheus generate` makes it: HS512 over the claims, signed with the secret key.
fn metrics_token(subject: &str, issuer: &str, secret_key: &str) -> String {
    let claims = serde_json::json!({"sub": subject, "iss": issuer, "exp": (Timestamp::now() + Duration::from_secs(3600)).unix()});
    jsonwebtoken::encode(&jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS512), &claims, &jsonwebtoken::EncodingKey::from_secret(secret_key.as_bytes())).unwrap()
}

async fn authorized(server: &TestServer, request: &ReqHead) -> bool {
    metrics_authorize(&AuthCtx::of(server.app), &ctx(), request).await.is_ok()
}

#[test]
fn a_node_token_is_a_bearer_token_that_names_the_access_key() {
    let token = authenticate_node("node-access-key", "node-secret-key-1234").unwrap();
    assert_eq!(token.split('.').count(), 3, "a JWT");
    let claims = jsonwebtoken::decode::<serde_json::Value>(&token, &jsonwebtoken::DecodingKey::from_secret(b"node-secret-key-1234"), &{
        let mut validation = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::HS512);
        validation.validate_exp = false;
        validation.validate_aud = false;
        validation
    })
    .unwrap()
    .claims;
    assert_eq!(claims["accessKey"], "node-access-key");
    assert!(jsonwebtoken::decode::<serde_json::Value>(&token, &jsonwebtoken::DecodingKey::from_secret(b"another-secret-key"), &{
        let mut validation = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::HS512);
        validation.validate_aud = false;
        validation
    })
    .is_err());
}

#[test]
fn the_bearer_prefix_is_removed_in_any_case_and_an_empty_value_is_no_token() {
    assert_eq!(bearer_token("Bearer abc.def"), Some("abc.def".to_string()));
    assert_eq!(bearer_token("bearer abc"), Some("abc".to_string()));
    assert_eq!(bearer_token("BEARER abc"), Some("abc".to_string()));
    assert_eq!(bearer_token("abc.def"), Some("abc.def".to_string()), "a value without the prefix is the token");
    assert_eq!(bearer_token("Bearer"), Some("Bearer".to_string()));
    assert_eq!(bearer_token("héllo wörld"), Some("héllo wörld".to_string()), "a value that is not ASCII at the prefix length");
    assert_eq!(bearer_token(""), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_cached_node_token_is_the_one_the_boot_stored() {
    let server = TestServer::start("jwt-cached").await;
    *server.app.iam.node_auth_token.write() = "stored-token".to_string();
    let cached = new_cached_auth_token(&server.app.iam);
    assert_eq!(cached(), "stored-token");
    *server.app.iam.node_auth_token.write() = "rotated-token".to_string();
    assert_eq!(cached(), "rotated-token", "the cache reads the current token on every call");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_metrics_request_needs_a_bearer_token_that_is_signed_for_prometheus() {
    let server = TestServer::start("jwt-metrics-root").await;
    assert!(!authorized(&server, &request_with(&[])).await, "no token");
    assert!(!authorized(&server, &request_with(&[("authorization", String::new())])).await, "an empty header");
    assert!(!authorized(&server, &bearer("not-a-token")).await, "garbage");
    assert!(authorized(&server, &bearer(&metrics_token(ROOT_ACCESS_KEY, "prometheus", ROOT_SECRET_KEY))).await, "the root user may scrape");
    assert!(authorized(&server, &request_with(&[("authorization", metrics_token(ROOT_ACCESS_KEY, "prometheus", ROOT_SECRET_KEY))])).await, "the prefix is optional");
    assert!(!authorized(&server, &bearer(&metrics_token(ROOT_ACCESS_KEY, "someone-else", ROOT_SECRET_KEY))).await, "another issuer");
    assert!(!authorized(&server, &bearer(&metrics_token(ROOT_ACCESS_KEY, "", ROOT_SECRET_KEY))).await, "no issuer");
    assert!(!authorized(&server, &bearer(&metrics_token(ROOT_ACCESS_KEY, "prometheus", "a-different-secret-key"))).await, "signed with another key");
    let accesskey_claim = {
        let claims = serde_json::json!({"accessKey": ROOT_ACCESS_KEY, "iss": "prometheus", "exp": (Timestamp::now() + Duration::from_secs(60)).unix()});
        jsonwebtoken::encode(&jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS512), &claims, &jsonwebtoken::EncodingKey::from_secret(ROOT_SECRET_KEY.as_bytes())).unwrap()
    };
    assert!(authorized(&server, &bearer(&accesskey_claim)).await, "the access key may be named by the accessKey claim");
    let expired = {
        let claims = serde_json::json!({"sub": ROOT_ACCESS_KEY, "iss": "prometheus", "exp": 1});
        jsonwebtoken::encode(&jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS512), &claims, &jsonwebtoken::EncodingKey::from_secret(ROOT_SECRET_KEY.as_bytes())).unwrap()
    };
    assert!(!authorized(&server, &bearer(&expired)).await, "an expired token");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_metrics_token_of_a_user_is_checked_against_the_user_and_its_policy() {
    let server = TestServer::start("jwt-metrics-user").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.set_policy(&ctx, "scrape", policy_of(PROMETHEUS_POLICY)).await.unwrap();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    iam.create_user(&ctx, "bob", user_request("bob-secret-key")).await.unwrap();
    iam.policy_db_set(&ctx, MappedPolicyKey { name: "alice", user_type: REG_USER, is_group: false }, "scrape").await.unwrap();

    assert!(authorized(&server, &bearer(&metrics_token("alice", "prometheus", "alice-secret-key"))).await, "a user with the policy");
    assert!(!authorized(&server, &bearer(&metrics_token("bob", "prometheus", "bob-secret-key"))).await, "a user without the policy");
    assert!(!authorized(&server, &bearer(&metrics_token("nobody", "prometheus", "nobody-secret-key"))).await, "an unknown user");
    assert!(!authorized(&server, &bearer(&metrics_token("alice", "prometheus", "bob-secret-key"))).await, "signed with the key of another user");

    iam.set_user_status(&ctx, "alice", s3lite_services::admin_types::ACCOUNT_DISABLED).await.unwrap();
    assert!(!authorized(&server, &bearer(&metrics_token("alice", "prometheus", "alice-secret-key"))).await, "a disabled user");
    iam.set_user_status(&ctx, "alice", s3lite_services::admin_types::ACCOUNT_ENABLED).await.unwrap();
    assert!(authorized(&server, &bearer(&metrics_token("alice", "prometheus", "alice-secret-key"))).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_metrics_token_of_a_service_account_is_checked_with_the_policy_of_its_parent_and_its_session_policy() {
    let server = TestServer::start("jwt-metrics-svc").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.set_policy(&ctx, "scrape", policy_of(PROMETHEUS_POLICY)).await.unwrap();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    iam.policy_db_set(&ctx, MappedPolicyKey { name: "alice", user_type: REG_USER, is_group: false }, "scrape").await.unwrap();
    let (inheriting, _) = iam.new_service_account(&ctx, "alice", Vec::new(), NewServiceAccountOpts::default()).await.unwrap();
    let (root_owned, _) = iam.new_service_account(&ctx, ROOT_ACCESS_KEY, Vec::new(), NewServiceAccountOpts::default()).await.unwrap();
    let with_policy = NewServiceAccountOpts { session_policy: Some(policy_of(PROMETHEUS_POLICY)), ..Default::default() };
    let (restricted, _) = iam.new_service_account(&ctx, ROOT_ACCESS_KEY, Vec::new(), with_policy).await.unwrap();

    let request = |credentials: &auth::Credentials| request_with(&[("authorization", format!("Bearer {}", metrics_token(&credentials.access_key, "prometheus", &credentials.secret_key)))]);
    assert!(authorized(&server, &request(&inheriting)).await, "a service account of a user that may scrape");
    assert!(authorized(&server, &request(&root_owned)).await, "a service account of the root user");
    assert!(authorized(&server, &request(&restricted)).await, "its session policy allows the scrape");
    let with_token = request_with(&[("authorization", format!("Bearer {}", metrics_token(&inheriting.access_key, "prometheus", &inheriting.secret_key))), ("x-amz-security-token", inheriting.session_token.clone())]);
    assert!(!authorized(&server, &with_token).await, "a service account does not send its session token");

    assert!(iam.delete_policy(&ctx, "scrape", true).await.is_err(), "the policy is in use");
    iam.policy_db_set(&ctx, MappedPolicyKey { name: "alice", user_type: REG_USER, is_group: false }, "").await.unwrap();
    assert!(!authorized(&server, &request(&inheriting)).await, "the parent lost its policy");
    assert!(authorized(&server, &request(&root_owned)).await);
}

/// Turns the access of the root user off, as `mc admin config set api root_access=off` does.
async fn disable_root_access(server: &TestServer) {
    let defaults = s3lite_services::internal::config::DEFAULT_KVS.read().clone();
    let mut config = s3lite_services::internal::config::new();
    config.set_kvs("api root_access=off", &defaults).unwrap();
    let ctx = ctx();
    ConfigApplier::new(server.app).apply_with(&ApplyArgs { ctx: &ctx, server_config: &config, drive_counts: vec![4], legacy: false }, s3lite_services::internal::config::API_SUB_SYS).await.unwrap();
    assert!(!server.app.cells.cfg.api_config.permit_root_access());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_the_root_access_turned_off_neither_the_root_user_nor_its_accounts_may_scrape() {
    let server = TestServer::start("jwt-metrics-no-root").await;
    let iam = server.iam();
    let (owned, _) = iam.new_service_account(&ctx(), ROOT_ACCESS_KEY, Vec::new(), NewServiceAccountOpts::default()).await.unwrap();
    assert!(authorized(&server, &bearer(&metrics_token(ROOT_ACCESS_KEY, "prometheus", ROOT_SECRET_KEY))).await);
    disable_root_access(&server).await;
    assert!(!authorized(&server, &bearer(&metrics_token(ROOT_ACCESS_KEY, "prometheus", ROOT_SECRET_KEY))).await, "the root user");
    let request = request_with(&[("authorization", format!("Bearer {}", metrics_token(&owned.access_key, "prometheus", &owned.secret_key)))]);
    assert!(!authorized(&server, &request).await, "an account of the root user");
}
