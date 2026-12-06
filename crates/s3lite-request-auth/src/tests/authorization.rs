use crate::auth_handler::{
    PutCaller, authorize_bucket_request_with, authorize_head_with, authorize_replication_delete_with,
    delete_object_action, get_claims_from_token_with, is_put_action_allowed_caller_with,
    must_get_claims_from_head_with, proxy_head_by_node_index, proxy_head_by_token,
};
use crate::cmd::{AppState, AuthCtx, BucketPolicyQueries, ProxyCtx, ReqHead, TagCtx, get_key_separator};
use crate::install_request_auth;
use crate::internal::logger::{ReqInfo, request_info, set_req_info};
use crate::jwt::authenticate_node;
use crate::lowered::{HeadAuthorization, authorize_request_with_existing_tags_with};
use ::http::{HeaderMap, Method, Uri};
use bytes::Bytes;
use s3lite_auth::auth;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::roundtrip::{HttpRequest, HttpResponse, ReqBody, RoundTripper};
use s3lite_policy::domain::policy;
use s3lite_types::cmd::{Endpoint, ProxyEndpoint};
use s3lite_types::reloc::api_errors::{ERR_ACCESS_DENIED, ERR_NONE};
use std::sync::Arc;

const BUCKET: &str = "example-bucket";
const OBJECT: &str = "object.txt";
const POLICY: &str = r#"{
    "Version": "2012-10-17",
    "Statement": [
        {"Effect":"Allow","Principal":"*","Action":"s3:ListBucket","Resource":"arn:aws:s3:::example-bucket"},
        {"Effect":"Allow","Principal":"*","Action":"s3:GetObject","Resource":"arn:aws:s3:::example-bucket/object.txt",
            "Condition":{"StringEquals":{"s3:ExistingObjectTag/category":"published"}}},
        {"Effect":"Allow","Principal":"*","Action":"s3:DeleteObject","Resource":"arn:aws:s3:::example-bucket/object.txt",
            "Condition":{"Null":{"s3:versionid":"true"}}},
        {"Effect":"Allow","Principal":"*","Action":"s3:DeleteObjectVersion","Resource":"arn:aws:s3:::example-bucket/object.txt",
            "Condition":{"StringEquals":{"s3:versionid":"approved-version"}}},
        {"Effect":"Allow","Principal":"*","Action":"s3:PutObjectRetention","Resource":"arn:aws:s3:::example-bucket/object.txt"}
    ]
}"#;

struct LocalBucketPolicy(Arc<policy::BucketPolicy>);

s3lite_service_core::impl_hub_any!(LocalBucketPolicy);

#[async_trait::async_trait]
impl BucketPolicyQueries for LocalBucketPolicy {
    async fn get_value(&self, bucket: &str) -> anyhow::Result<Arc<policy::BucketPolicy>> {
        assert_eq!(bucket, BUCKET);
        Ok(self.0.clone())
    }

    async fn is_allowed(&self, args: policy::BucketPolicyArgs) -> bool {
        self.get_value(&args.bucket_name).await.unwrap().is_allowed(&args)
    }
}

fn app_with_policy() -> AppState {
    let app = AppState::new();
    let policy = policy::parse_bucket_policy_config(POLICY.as_bytes(), BUCKET).unwrap();
    app.buckets
        .policy_sys
        .svc_set(Some(Arc::new(LocalBucketPolicy(Arc::new(policy)))));
    app
}

fn context(object: &str, version_id: &str) -> Ctx {
    set_req_info(
        &Ctx::background(),
        ReqInfo {
            bucket_name: BUCKET.to_owned().into(),
            object_name: object.to_owned().into(),
            version_id: version_id.to_owned().into(),
            region: "us-east-1".to_owned().into(),
            ..Default::default()
        },
    )
}

fn head(method: Method, target: &str, headers: &HeaderMap) -> ReqHead {
    ReqHead::new(&method, &target.parse::<Uri>().unwrap(), headers, "127.0.0.1:1", false)
}

#[tokio::test]
async fn the_installed_authority_falls_back_to_list_bucket_and_restores_the_object() {
    let app = app_with_policy();
    let auth = AuthCtx::of(&app);
    install_request_auth(&app.iam);
    let authority = app.iam.request_auth.svc_get().unwrap();
    let req = head(Method::GET, "/example-bucket", &HeaderMap::new());

    assert_eq!(
        authority
            .authorize_request(&auth, &context("", ""), &req, policy::LIST_BUCKET_VERSIONS_ACTION)
            .await,
        ERR_NONE
    );
    let on_object = context(OBJECT, "");
    assert_eq!(
        authority
            .authorize_request(&auth, &on_object, &req, policy::LIST_BUCKET_VERSIONS_ACTION)
            .await,
        ERR_ACCESS_DENIED
    );
    assert_eq!(
        authorize_bucket_request_with(&auth, &on_object, &req, policy::LIST_BUCKET_ACTION).await,
        ERR_NONE
    );
    assert_eq!(request_info(&on_object).object_name.get(), OBJECT);
    let bucket = context("", "");
    let evaluation = HeadAuthorization::from_request(&auth, &bucket, &req, policy::LIST_BUCKET_ACTION, TagCtx::default());
    assert!(evaluation.is_allowed(policy::LIST_BUCKET_ACTION).await);
}

#[tokio::test]
async fn reading_a_tagged_object_requires_the_existing_policy_tag() {
    let app = app_with_policy();
    let auth = AuthCtx::of(&app);
    let ctx = context(OBJECT, "");
    let req = head(Method::GET, "/example-bucket/object.txt", &HeaderMap::new());
    assert_eq!(
        authorize_head_with(&auth, &ctx, &req, policy::GET_OBJECT_ACTION).await,
        ERR_ACCESS_DENIED
    );
    assert_eq!(
        authorize_request_with_existing_tags_with(&auth, &ctx, &req, policy::GET_OBJECT_ACTION, "category=draft").await,
        ERR_ACCESS_DENIED
    );
    assert_eq!(
        authorize_request_with_existing_tags_with(&auth, &ctx, &req, policy::GET_OBJECT_ACTION, "category=published")
            .await,
        ERR_NONE
    );
}

#[tokio::test]
async fn delete_uses_the_action_and_condition_of_the_effective_version() {
    let app = app_with_policy();
    let auth = AuthCtx::of(&app);
    let req = head(Method::DELETE, "/example-bucket/object.txt", &HeaderMap::new());
    let current = delete_object_action("");
    assert_eq!(current, policy::DELETE_OBJECT_ACTION);
    assert_eq!(
        authorize_head_with(&auth, &context(OBJECT, ""), &req, current).await,
        ERR_NONE
    );
    let version = delete_object_action("approved-version");
    assert_eq!(version, policy::DELETE_OBJECT_VERSION_ACTION);
    assert_eq!(
        authorize_head_with(&auth, &context(OBJECT, "approved-version"), &req, version).await,
        ERR_NONE
    );
    assert_eq!(
        authorize_head_with(&auth, &context(OBJECT, "other-version"), &req, version).await,
        ERR_ACCESS_DENIED
    );
}

#[tokio::test]
async fn replication_delete_propagates_a_refusal_and_allows_the_current_object() {
    let app = app_with_policy();
    let auth = AuthCtx::of(&app);
    let req = head(Method::DELETE, "/example-bucket/object.txt", &HeaderMap::new());
    assert_eq!(
        authorize_replication_delete_with(&auth, &context("unlisted.txt", ""), &req).await,
        ERR_ACCESS_DENIED
    );
    assert_eq!(
        authorize_replication_delete_with(&auth, &context(OBJECT, ""), &req).await,
        ERR_NONE
    );
}

#[tokio::test]
async fn explicit_retention_requires_permission_while_the_bucket_default_does_not() {
    let app = app_with_policy();
    let auth = AuthCtx::of(&app);
    let cred = auth::anonymous_credentials();
    let caller = |object_name| PutCaller {
        bucket_name: BUCKET,
        object_name,
        request_tags: None,
        cred: &cred,
        owner: false,
    };
    let action = policy::PUT_OBJECT_RETENTION_ACTION;
    let empty = head(Method::PUT, "/example-bucket/object.txt", &HeaderMap::new());
    assert_eq!(
        is_put_action_allowed_caller_with(&auth, &empty, action, caller("unlisted.txt")).await,
        ERR_NONE
    );
    assert_eq!(
        is_put_action_allowed_caller_with(&auth, &empty, policy::PUT_OBJECT_ACTION, caller(OBJECT)).await,
        ERR_ACCESS_DENIED
    );

    for (name, value) in [
        ("x-amz-object-lock-mode", "GOVERNANCE"),
        ("x-amz-object-lock-retain-until-date", "2030-01-01T00:00:00Z"),
        ("x-s3lite-source-replication-retention-timestamp", "2024-01-01T00:00:00Z"),
    ] {
        let mut headers = HeaderMap::new();
        headers.insert(name, value.parse().unwrap());
        let explicit = head(Method::PUT, "/example-bucket/object.txt", &headers);
        assert_eq!(
            is_put_action_allowed_caller_with(&auth, &explicit, action, caller(OBJECT)).await,
            ERR_NONE,
            "{name} reaches the retention policy"
        );
        assert_eq!(
            is_put_action_allowed_caller_with(&auth, &explicit, action, caller("unlisted.txt")).await,
            ERR_ACCESS_DENIED,
            "{name} still requires the retention permission"
        );
    }
}

#[test]
fn a_list_all_buckets_check_is_never_classified_as_anonymous() {
    let app = AppState::new();
    let auth = AuthCtx::of(&app);
    let req = head(Method::GET, "/", &HeaderMap::new());
    let mut evaluation = HeadAuthorization {
        auth: &auth,
        head: &req,
        tags: TagCtx::default(),
        action: policy::LIST_ALL_MY_BUCKETS_ACTION,
        cred: auth::anonymous_credentials(),
        owner: false,
        region: String::new(),
        bucket: String::new(),
        object: String::new(),
        version_id: String::new(),
    };
    assert!(!evaluation.is_anonymous());
    evaluation.action = policy::LIST_BUCKET_ACTION;
    assert!(evaluation.is_anonymous());
    evaluation.cred.access_key = "ordinary-user".into();
    assert!(!evaluation.is_anonymous());
}

#[tokio::test]
async fn the_authority_forwards_metrics_auth_and_returns_claims_signed_by_the_configured_key() {
    let app = AppState::new();
    {
        let mut cred = app.iam.active_cred.write();
        cred.access_key = "coverage-root".into();
        cred.secret_key = "coverage-test-only-key".into();
    }
    app.cells.cfg.api_config.mu.write().root_access = true;
    let auth = AuthCtx::of(&app);
    install_request_auth(&app.iam);
    let authority = app.iam.request_auth.svc_get().unwrap();
    let token = authenticate_node("coverage-root", "coverage-test-only-key").unwrap();
    let mut headers = HeaderMap::new();
    headers.insert("authorization", format!("Bearer {token}").parse().unwrap());
    let req = head(Method::GET, "/metrics", &headers);

    assert_eq!(
        get_claims_from_token_with(&auth, &token).unwrap()["accessKey"],
        "coverage-root"
    );
    assert!(get_claims_from_token_with(&auth, "").is_err());
    let (claims, groups, owner) = authority
        .metrics_request_authenticate(&auth, &Ctx::background(), &req)
        .await
        .unwrap();
    assert_eq!(claims.unwrap().map()["accessKey"], "coverage-root");
    assert!(groups.is_empty() && owner);

    assert!(must_get_claims_from_head_with(&auth, &req).is_empty());
    headers.insert("x-amz-security-token", token.parse().unwrap());
    let with_session = head(Method::GET, "/metrics", &headers);
    assert_eq!(must_get_claims_from_head_with(&auth, &with_session)["accessKey"], "coverage-root");
}

#[tokio::test]
async fn metrics_can_identify_a_root_token_by_its_subject() {
    let app = AppState::new();
    app.iam.active_cred.write().access_key = "metrics-root".into();
    app.iam.active_cred.write().secret_key = "metrics-unit-secret".into();
    app.cells.cfg.api_config.mu.write().root_access = true;
    let auth = AuthCtx::of(&app);
    install_request_auth(&app.iam);
    let authority = app.iam.request_auth.svc_get().unwrap();
    let expiry = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + 600;
    let token = jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS512),
        &serde_json::json!({ "sub": "metrics-root", "exp": expiry }),
        &jsonwebtoken::EncodingKey::from_secret(b"metrics-unit-secret"),
    )
    .unwrap();
    let mut headers = HeaderMap::new();
    headers.insert("authorization", format!("Bearer {token}").parse().unwrap());
    let request = head(Method::GET, "/metrics", &headers);

    let (claims, groups, owner) = authority.metrics_request_authenticate(&auth, &Ctx::background(), &request).await.unwrap();
    assert_eq!(claims.unwrap().map()["sub"], "metrics-root");
    assert!(groups.is_empty() && owner);
}

struct LocalPeer;

#[async_trait::async_trait]
impl RoundTripper for LocalPeer {
    async fn round_trip_streaming(&self, _: ::http::Request<ReqBody>) -> anyhow::Result<::http::Response<ReqBody>> {
        unreachable!("auth proxy sends a buffered request")
    }

    async fn round_trip(&self, request: HttpRequest) -> anyhow::Result<HttpResponse> {
        assert_eq!(request.method(), Method::POST);
        if request.uri().path() == "/unavailable" {
            return Err(s3lite_ctx::CtxError::Canceled.into());
        }
        assert_eq!(request.uri(), "http://peer.test:9000/request");
        Ok(::http::Response::builder()
            .status(202)
            .header("x-peer", "peer.test")
            .body(request.into_body())?)
    }
}

#[tokio::test]
async fn routing_to_a_peer_preserves_the_reply_and_the_token_body() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let proxy = ProxyCtx { rt: app.host_ports(), ctx: &ctx };
    let endpoint = Endpoint {
        url: s3lite_urlkit::URL { host: "peer.test:9000".into(), ..Default::default() },
        ..Default::default()
    };
    let local = Endpoint { is_local: true, ..endpoint.clone() };
    *app.cells.rt.proxy_endpoints.write() = vec![
        ProxyEndpoint { endpoint: local, transport: None },
        ProxyEndpoint { endpoint, transport: Some(Arc::new(LocalPeer)) },
    ];
    let request = head(Method::POST, "/request", &HeaderMap::new());

    for index in [-1, 0, 2] {
        assert!(proxy_head_by_node_index(&proxy, &request, index, true).await.is_none());
    }
    let reply = proxy_head_by_node_index(&proxy, &request, 1, true).await.unwrap();
    assert_eq!(reply.status, 202);
    assert_eq!(reply.headers["x-peer"], "peer.test");
    assert!(reply.body.is_empty());

    let body = Bytes::from_static(b"request body");
    let (token, reply) = proxy_head_by_token(&proxy, &request, &body, "local-token", true).await;
    assert_eq!(token, "local-token");
    assert!(reply.is_none());
    let remote_token = format!("remote-token{}1", get_key_separator());
    let (token, reply) = proxy_head_by_token(&proxy, &request, &body, &remote_token, true).await;
    assert_eq!(token, "remote-token");
    assert_eq!(reply.unwrap().body, body);

    let unavailable = head(Method::POST, "/unavailable", &HeaderMap::new());
    assert!(proxy_head_by_node_index(&proxy, &unavailable, 1, true).await.is_none());
    let (_, reply) = proxy_head_by_token(&proxy, &unavailable, &body, &remote_token, true).await;
    assert!(reply.unwrap().status >= 400);
}
