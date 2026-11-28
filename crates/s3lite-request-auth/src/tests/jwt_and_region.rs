//! The bearer token of a request, the token of a node, the root token of the metrics endpoint and the region a request is signed for.
use crate::cmd::{AppState, AuthCtx, ReqHead};
use crate::jwt::{authenticate_node, authorization_token, bearer_token, metrics_request_authenticate_using, metrics_request_authenticate_with, DEFAULT_INTER_NODE_JWT_EXPIRY};
use crate::sigv4_verify::region::{credential_region, signed_region};
use s3lite_auth::auth;
use s3lite_ctx::Ctx;
use s3lite_ports::hubs::iam::CredentialLookup;
use s3lite_rpc_proto::cmd::AuthTokenError;
use s3lite_types::reloc::iam::UserIdentity;
use std::sync::Arc;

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

struct LocalUser {
    user: UserIdentity,
    found: bool,
}

#[async_trait::async_trait]
impl CredentialLookup for LocalUser {
    async fn get_user(&self, _: &Ctx, key: &str) -> (UserIdentity, bool) {
        assert_eq!(key, self.user.credentials.access_key);
        (self.user.clone(), self.found)
    }

    async fn check_key(&self, _: &Ctx, _: &str) -> anyhow::Result<(UserIdentity, bool)> {
        unreachable!("metrics look up credentials by name")
    }

    fn identity_record(&self, _: &str) -> anyhow::Result<(UserIdentity, bool)> {
        unreachable!("metrics look up credentials by name")
    }

    fn is_temp_user(&self, _: &str) -> anyhow::Result<(bool, String)> {
        unreachable!("metrics look up credentials by name")
    }

    fn is_service_account(&self, _: &str) -> anyhow::Result<(bool, String)> {
        unreachable!("metrics look up credentials by name")
    }
}

#[tokio::test]
async fn metrics_authenticates_a_named_credential_and_returns_its_groups() {
    let app = app_with_root(true);
    let auth = AuthCtx::of(app);
    let ctx = Ctx::background();
    let key = "metrics-reader";
    let secret = "reader-test-secret";
    let cred = auth::Credentials {
        access_key: key.to_owned(),
        secret_key: secret.to_owned(),
        status: auth::ACCOUNT_ON.to_owned(),
        groups: vec!["operators".to_owned()],
        ..Default::default()
    };
    let token = authenticate_node(key, secret).unwrap();
    let bearer = format!("Bearer {token}");
    let request = head("/metrics", &[("authorization", &bearer)]);
    let users = Arc::new(LocalUser { user: UserIdentity { credentials: cred.clone(), ..Default::default() }, found: true });
    let (claims, groups, owner) = metrics_request_authenticate_using(&auth, &ctx, &request, &users).await.unwrap();
    assert_eq!(claims.unwrap().map()["accessKey"], key);
    assert_eq!(groups, ["operators"]);
    assert!(!owner);

    let missing = metrics_request_authenticate_using(&auth, &ctx, &head("/metrics", &[]), &users).await.unwrap_err();
    assert!(s3lite_errkit::has(&missing, &AuthTokenError::NoAuthToken), "{missing}");

    let expiry = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + 600;
    let root_subject = jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS512),
        &serde_json::json!({ "sub": "rootkey", "exp": expiry }),
        &jsonwebtoken::EncodingKey::from_secret(b"rootsecret"),
    ).unwrap();
    for root_token in [authenticate_node("rootkey", "rootsecret").unwrap(), root_subject] {
        let root_request = head("/metrics", &[("authorization", &format!("Bearer {root_token}"))]);
        let (claims, groups, owner) = metrics_request_authenticate_using(&auth, &ctx, &root_request, &users).await.unwrap();
        let map = claims.unwrap().map();
        assert_eq!(map.get("accessKey").or_else(|| map.get("sub")).unwrap(), "rootkey");
        assert!(groups.is_empty());
        assert!(owner);
        app.cells.cfg.api_config.mu.write().root_access = false;
        let refused = metrics_request_authenticate_using(&auth, &ctx, &root_request, &users).await.unwrap_err();
        assert!(s3lite_errkit::has(&refused, &AuthTokenError::Authentication), "{refused}");
        app.cells.cfg.api_config.mu.write().root_access = true;
    }

    let malformed = head("/metrics", &[("authorization", "Bearer not.a.token")]);
    let err = metrics_request_authenticate_using(&auth, &ctx, &malformed, &users).await.unwrap_err();
    assert!(s3lite_errkit::has(&err, &AuthTokenError::Authentication), "{err}");

    let wrong = authenticate_node(key, "different-unit-key").unwrap();
    let wrong_signature = head("/metrics", &[("authorization", &format!("Bearer {wrong}"))]);
    let err = metrics_request_authenticate_using(&auth, &ctx, &wrong_signature, &users).await.unwrap_err();
    assert!(s3lite_errkit::has(&err, &AuthTokenError::Authentication), "{err}");

    let with_session = head("/metrics", &[("authorization", &bearer), ("x-amz-security-token", &token)]);
    let err = metrics_request_authenticate_using(&auth, &ctx, &with_session, &users).await.unwrap_err();
    assert!(s3lite_errkit::has(&err, &AuthTokenError::Authentication), "{err}");

    for status in [auth::ACCOUNT_ON, auth::ACCOUNT_OFF] {
        let credentials = auth::Credentials { status: status.to_owned(), ..cred.clone() };
        let unavailable = Arc::new(LocalUser { user: UserIdentity { credentials, ..Default::default() }, found: false });
        let err = metrics_request_authenticate_using(&auth, &ctx, &request, &unavailable).await.unwrap_err();
        assert!(s3lite_errkit::has(&err, &AuthTokenError::Authentication), "{err}");
    }
}

#[tokio::test]
async fn metrics_applies_embedded_claims_and_root_access_to_a_service_account() {
    let app = app_with_root(true);
    let auth = AuthCtx::of(app);
    let ctx = Ctx::background();
    let key = "metrics-service";
    let secret = "service-unit-secret";
    let bearer = format!("Bearer {}", authenticate_node(key, secret).unwrap());
    let request = head("/metrics", &[("authorization", &bearer)]);
    let expiry = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + 600;
    // Base64 for a session policy allowing only ListBucket on example-bucket.
    const LIST_ONLY: &str = "eyJWZXJzaW9uIjoiMjAxMi0xMC0xNyIsIlN0YXRlbWVudCI6W3siRWZmZWN0IjoiQWxsb3ciLCJBY3Rpb24iOiJzMzpMaXN0QnVja2V0IiwiUmVzb3VyY2UiOiJhcm46YXdzOnMzOjo6ZXhhbXBsZS1idWNrZXQifV19";

    for session_policy in [None, Some(LIST_ONLY)] {
        let mut claims = serde_json::json!({ "accessKey": key, "exp": expiry, "team": "operations" });
        if let Some(session_policy) = session_policy {
            claims[s3lite_policy::domain::policy::SESSION_POLICY_NAME] = serde_json::json!(session_policy);
        }
        let session_token = jsonwebtoken::encode(
            &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS512),
            &claims,
            &jsonwebtoken::EncodingKey::from_secret(secret.as_bytes()),
        ).unwrap();
        let credentials = auth::Credentials {
            access_key: key.to_owned(),
            secret_key: secret.to_owned(),
            parent_user: "rootkey".to_owned(),
            groups: vec!["operators".to_owned()],
            claims: [(auth::IAM_POLICY_CLAIM_NAME_SA.to_owned(), serde_json::json!("inherited-policy"))].into(),
            session_token,
            ..Default::default()
        };
        let users = Arc::new(LocalUser { user: UserIdentity { credentials, ..Default::default() }, found: true });
        let (claims, groups, owner) = metrics_request_authenticate_using(&auth, &ctx, &request, &users).await.unwrap();
        assert_eq!(claims.unwrap().map()["team"], "operations");
        assert_eq!(groups, ["operators"]);
        assert_eq!(owner, session_policy.is_none());

        app.cells.cfg.api_config.mu.write().root_access = false;
        let err = metrics_request_authenticate_using(&auth, &ctx, &request, &users).await.unwrap_err();
        assert!(s3lite_errkit::has(&err, &AuthTokenError::AccessKeyDisabled), "{err}");
        app.cells.cfg.api_config.mu.write().root_access = true;
    }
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
