//! The bearer token of a request, the token of a node, the root token of the metrics endpoint and the region a request is signed for.
use crate::cmd::{AppState, AuthCtx, ReqHead};
use crate::jwt::{authenticate_node, authorization_token, bearer_token, metrics_request_authenticate_with, DEFAULT_INTER_NODE_JWT_EXPIRY};
use crate::sigv4_verify::region::{credential_region, signed_region};
use s3lite_ctx::Ctx;
use s3lite_rpc_proto::cmd::AuthTokenError;

fn head(target: &str, headers: &[(&str, &str)]) -> ReqHead {
    let mut map = ::http::HeaderMap::new();
    for (name, value) in headers {
        map.insert(::http::HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
    }
    ReqHead::new(&::http::Method::GET, &target.parse::<::http::Uri>().unwrap(), &map, "", false)
}

const SCOPE: &str = "AKIAEXAMPLE/20240506/eu-west-1/s3/aws4_request";

#[test]
fn a_bearer_token_loses_its_prefix_in_any_case_and_an_empty_header_has_none() {
    assert_eq!(bearer_token(""), None);
    assert_eq!(bearer_token("Bearer abc"), Some("abc".to_string()));
    assert_eq!(bearer_token("bEaReR abc"), Some("abc".to_string()));
    assert_eq!(bearer_token("abc"), Some("abc".to_string()), "a header without the prefix is the token");
    assert_eq!(bearer_token("Bear"), Some("Bear".to_string()), "a header shorter than the prefix is the token");
    assert_eq!(authorization_token(&head("/", &[("authorization", "Bearer t0k3n")])), Some("t0k3n".to_string()));
    assert_eq!(authorization_token(&head("/", &[])), None);
}

#[test]
fn the_token_of_a_node_is_signed_with_the_secret_and_names_the_access_key() {
    let token = authenticate_node("node-key", "node-secret").unwrap();
    let mut validation = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::HS512);
    validation.required_spec_claims.clear();
    validation.validate_exp = false;
    validation.validate_aud = false;
    let decoded = jsonwebtoken::decode::<serde_json::Value>(&token, &jsonwebtoken::DecodingKey::from_secret(b"node-secret"), &validation).unwrap();
    assert_eq!(decoded.claims["accessKey"], "node-key");
    let expiry = decoded.claims["exp"].as_u64().expect("an expiry");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    assert!(expiry > now + DEFAULT_INTER_NODE_JWT_EXPIRY.as_secs() - 60, "the token of a node lives about a hundred years");
    assert!(jsonwebtoken::decode::<serde_json::Value>(&token, &jsonwebtoken::DecodingKey::from_secret(b"other"), &validation).is_err());
}

fn app_with_root(permit_root: bool) -> &'static AppState {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    {
        let mut credentials = app.iam.active_cred.write();
        credentials.access_key = "rootkey".to_string();
        credentials.secret_key = "rootsecret".to_string();
    }
    app.cells.cfg.api_config.mu.write().root_access = permit_root;
    app
}

#[tokio::test]
async fn the_metrics_endpoint_accepts_a_token_of_the_root_signed_with_its_secret() {
    let app = app_with_root(true);
    let token = authenticate_node("rootkey", "rootsecret").unwrap();
    let request = head("/metrics", &[("authorization", &format!("Bearer {token}"))]);
    let (claims, groups, owner) = metrics_request_authenticate_with(&AuthCtx::of(app), &Ctx::background(), &request).await.unwrap();
    assert!(claims.is_some() && groups.is_empty() && owner);
}

#[tokio::test]
async fn the_metrics_endpoint_refuses_a_missing_token_a_wrong_signature_and_a_root_that_may_not_come_in() {
    let app = app_with_root(true);
    let auth = AuthCtx::of(app);
    let missing = metrics_request_authenticate_with(&auth, &Ctx::background(), &head("/metrics", &[])).await.unwrap_err();
    assert!(s3lite_errkit::has(&missing, &AuthTokenError::NoAuthToken), "{missing}");
    let forged = authenticate_node("rootkey", "not-the-secret").unwrap();
    let wrong = metrics_request_authenticate_with(&auth, &Ctx::background(), &head("/metrics", &[("authorization", &format!("Bearer {forged}"))])).await.unwrap_err();
    assert!(s3lite_errkit::has(&wrong, &AuthTokenError::Authentication), "{wrong}");
    let garbage = metrics_request_authenticate_with(&auth, &Ctx::background(), &head("/metrics", &[("authorization", "Bearer not.a.token")])).await.unwrap_err();
    assert!(s3lite_errkit::has(&garbage, &AuthTokenError::Authentication), "{garbage}");

    let closed = app_with_root(false);
    let token = authenticate_node("rootkey", "rootsecret").unwrap();
    let refused = metrics_request_authenticate_with(&AuthCtx::of(closed), &Ctx::background(), &head("/metrics", &[("authorization", &format!("Bearer {token}"))])).await.unwrap_err();
    assert!(s3lite_errkit::has(&refused, &AuthTokenError::Authentication), "root access is off: {refused}");
}

#[test]
fn the_region_of_a_request_is_the_region_of_the_scope_it_is_signed_for() {
    assert_eq!(credential_region(SCOPE), Some("eu-west-1".to_string()));
    assert_eq!(credential_region("not-a-scope"), None);
    let header = format!("AWS4-HMAC-SHA256 Credential={SCOPE}, SignedHeaders=host;x-amz-date, Signature=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef");
    assert_eq!(signed_region(&head("/b/o", &[("authorization", &header)])), Some("eu-west-1".to_string()));
    assert_eq!(signed_region(&head("/b/o", &[("authorization", "AWS4-HMAC-SHA256 garbage")])), None);
    let presigned = format!("/b/o?X-Amz-Credential={}", SCOPE.replace('/', "%2F"));
    assert_eq!(signed_region(&head(&presigned, &[])), Some("eu-west-1".to_string()));
    assert_eq!(signed_region(&head("/b/o?X-Amz-Credential=", &[])), None);
    assert_eq!(signed_region(&head("/b/o", &[])), None, "an unsigned request has no region");
}
