//! The front service: the s3s service and the tower stack around it (`stack`) behind the hyper-level hook of the server. It
//! answers every request that no surface (admin, STS, internode, health, metrics) claimed, so s3s owns the rest of the path
//! space: an unknown operation, a bad method or a reserved path is an S3 error document. The stack gives the requests the
//! cross-cutting behaviour (request id, headers, CORS, throttling, statistics, audit, panic recovery).
use crate::access::{IamAccess, IamAuth};
use crate::s3::Adapter;
use crate::s3conf::{self, Domains, StrictNames};
use crate::stack::{self, Stack};
use futures::future::BoxFuture;
use http_body_util::BodyExt;
use s3lite_http::internal::http::{FrontBody, FrontService};
use s3lite_services::cmd::AppState;
use s3s::service::{S3Service, S3ServiceBuilder};
use tower::ServiceExt;

pub(crate) struct S3Front {
    stack: Stack,
}

impl S3Front {
    pub(crate) fn new(state: &'static AppState) -> S3Front {
        S3Front { stack: stack::build(state, service(state)) }
    }
}

/// The s3s service: our credential lookup and authorization, the settings of the server, the bucket-name rules and the
/// virtual-host domains of the deployment.
pub(crate) fn service(state: &'static AppState) -> S3Service {
    let mut builder = S3ServiceBuilder::new(Adapter);
    builder.set_auth(IamAuth { state });
    builder.set_access(IamAccess { state });
    builder.set_config(s3conf::config());
    builder.set_validation(StrictNames);
    if let Some(hosts) = Domains::of(&state.rt.domain_names.read()) {
        builder.set_host(hosts);
    }
    builder.build()
}

type Incoming = hyper::Request<hyper::body::Incoming>;

impl FrontService for S3Front {
    fn serve(&self, request: Incoming) -> BoxFuture<'static, hyper::Response<FrontBody>> {
        let stack = self.stack.clone();
        Box::pin(async move {
            let resp = match stack.oneshot(request.map(axum::body::Body::new)).await {
                Ok(resp) => resp,
                Err(never) => match never {},
            };
            let (head, body) = resp.into_parts();
            hyper::Response::from_parts(head, body.map_err(std::io::Error::other).boxed_unsync())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::extract::Request;
    use http::{header, Method, StatusCode};
    use s3lite_services::cmd::{ErrorCodeMapExt, RequestsPool, VALID_SSE_REPLICATION_HEADERS};
    use s3lite_types::reloc::api_errors::{ERROR_CODES, ERR_INVALID_RESOURCE_NAME};
    use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
    use std::sync::Arc;

    /// The stack over a state that has no services installed: what is answered before an operation runs (headers,
    /// validity, CORS, throttling) is exactly what the layers do.
    fn stack_of() -> (&'static AppState, Stack) {
        let state: &'static AppState = Box::leak(Box::new(AppState::new()));
        (state, stack::build(state, service(state)))
    }

    fn request(method: Method, uri: &str, headers: &[(&str, &str)]) -> Request {
        let mut builder = Request::builder().method(method).uri(uri).header(header::HOST, "localhost:9000");
        for (k, header_value) in headers {
            builder = builder.header(*k, *header_value);
        }
        builder.body(Body::empty()).unwrap()
    }

    async fn answer(stack: &Stack, req: Request) -> (http::response::Parts, String) {
        let (head, body) = stack.clone().oneshot(req).await.unwrap().into_parts();
        let bytes = axum::body::to_bytes(body, 1 << 20).await.unwrap();
        (head, String::from_utf8_lossy(&bytes).into_owned())
    }

    #[tokio::test]
    async fn every_reply_has_the_identity_and_security_headers() {
        let (_, stack) = stack_of();
        let (head, body) = answer(&stack, request(Method::GET, "/photos/cat.png", &[])).await;
        for name in ["x-amz-request-id", "server", "x-content-type-options", "strict-transport-security", "x-xss-protection"] {
            assert!(head.headers.contains_key(name), "{name} missing");
        }
        let id = head.headers["x-amz-request-id"].to_str().unwrap();
        assert!(body.contains(&format!("<RequestId>{id}</RequestId>")), "the error document names the request id: {body}");
        assert!(body.contains("<Resource>/photos/cat.png</Resource>"), "{body}");
    }

    #[tokio::test]
    async fn a_dot_dot_component_is_refused_before_s3s_sees_it() {
        let (state, stack) = stack_of();
        let (head, body) = answer(&stack, request(Method::GET, "/photos/a/../b", &[])).await;
        assert_eq!(head.status, StatusCode::BAD_REQUEST);
        let code = ERROR_CODES.to_api_err(ERR_INVALID_RESOURCE_NAME).code;
        assert!(body.contains(&format!("<Code>{code}</Code>")), "{body}");
        assert_eq!(state.tele.http_stats.rejected_requests_invalid.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_reserved_metadata_header_is_refused() {
        let (_, stack) = stack_of();
        let name = format!("{RESERVED_METADATA_PREFIX}Anything");
        let (head, body) = answer(&stack, request(Method::PUT, "/photos/cat.png", &[(name.as_str(), "x")])).await;
        assert_eq!(head.status, StatusCode::BAD_REQUEST);
        assert!(body.contains("<Code>InvalidArgument</Code>"), "{body}");
    }

    /// A client can never set an internal key under either spelling of the prefix; the SSE headers a replication peer sends
    /// name the internal key (either spelling of it passes the guard).
    #[tokio::test]
    async fn the_internal_prefix_is_refused_under_either_spelling() {
        let (_, stack) = stack_of();
        for key in [
            "X-S3lite-Internal-Server-Side-Encryption-Context",
            "x-s3lite-internal-compression",
            "X-Minio-Internal-Server-Side-Encryption-Context",
            "x-minio-internal-compression",
            "X-MINIO-INTERNAL-actual-size",
        ] {
            let (head, _) = answer(&stack, request(Method::PUT, "/photos/cat.png", &[(key, "x")])).await;
            assert_eq!(head.status, StatusCode::BAD_REQUEST, "{key} must be refused");
        }
        for key in ["X-Minio-Internal-Server-Side-Encryption-Sealed-Key", "X-S3lite-Internal-Server-Side-Encryption-Sealed-Key"] {
            let (head, _) = answer(&stack, request(Method::PUT, "/photos/cat.png", &[(key, "x")])).await;
            assert_ne!(head.status, StatusCode::BAD_REQUEST, "{key} is a replication header");
        }
    }

    #[tokio::test]
    async fn a_replication_header_does_not_excuse_a_reserved_one() {
        let (_, stack) = stack_of();
        let replica = VALID_SSE_REPLICATION_HEADERS.keys().next().unwrap().clone();
        let reserved = format!("{RESERVED_METADATA_PREFIX}Anything");
        let headers = [(replica.as_str(), "x"), (reserved.as_str(), "y")];
        let (head, _) = answer(&stack, request(Method::PUT, "/photos/cat.png", &headers)).await;
        assert_eq!(head.status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn a_url_with_a_broken_escape_is_refused() {
        let (_, stack) = stack_of();
        let (head, _) = answer(&stack, request(Method::GET, "/photos/x/%zz/../y", &[])).await;
        assert_eq!(head.status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn two_authentication_types_are_refused() {
        let (_, stack) = stack_of();
        let uri = "/photos/cat.png?X-Amz-Credential=ak%2F20260101%2Fus-east-1%2Fs3%2Faws4_request";
        let (head, body) = answer(&stack, request(Method::GET, uri, &[("authorization", "AWS4-HMAC-SHA256 Credential=ak")])).await;
        assert_eq!(head.status, StatusCode::BAD_REQUEST);
        assert!(body.contains("multiple authentication types"), "{body}");
    }

    #[tokio::test]
    async fn a_preflight_is_answered_by_the_global_policy() {
        let (_, stack) = stack_of();
        let origin = "https://app.example.com";
        let req = request(Method::OPTIONS, "/photos/cat.png", &[("origin", origin), ("access-control-request-method", "PUT")]);
        let (head, _) = answer(&stack, req).await;
        assert_eq!(head.status, StatusCode::OK);
        assert_eq!(head.headers["access-control-allow-origin"], origin);
        assert_eq!(head.headers["access-control-allow-credentials"], "true");
        assert!(head.headers["access-control-allow-methods"].to_str().unwrap().contains("PUT"));
    }

    /// The front claims every request that no surface took, so the shapes the old claims table left to the old router are
    /// answered by s3s with an S3 error document (never a bare 404 of a router).
    #[tokio::test]
    async fn requests_of_no_known_operation_are_s3_error_documents() {
        let (_, stack) = stack_of();
        let shapes = [
            (Method::POST, "/photos?bogus"),
            (Method::PATCH, "/photos/cat.png"),
            (Method::GET, "/minio/anything/at/all"),
            (Method::PUT, "/photos/cat.png?torrent"),
            (Method::GET, "//"),
        ];
        for (method, uri) in shapes {
            let (head, body) = answer(&stack, request(method.clone(), uri, &[])).await;
            assert!(head.status.is_client_error() || head.status.is_server_error(), "{method} {uri}: {}", head.status);
            assert!(body.contains("<Error>") && body.contains("<RequestId>"), "{method} {uri}: {body}");
            assert!(head.headers.contains_key("x-amz-request-id"), "{method} {uri}");
        }
    }

    #[tokio::test]
    async fn an_actual_request_with_an_origin_gets_the_global_headers() {
        let (_, stack) = stack_of();
        let (head, _) = answer(&stack, request(Method::GET, "/photos/cat.png", &[("origin", "https://a.example.org")])).await;
        assert_eq!(head.headers["access-control-allow-origin"], "https://a.example.org");
        assert!(head.headers["access-control-expose-headers"].to_str().unwrap().contains("x-amz-request-id"));
    }

    #[tokio::test]
    async fn a_panic_of_a_handler_is_an_s3_error_document() {
        let (_, stack) = stack_of();
        // PutBucketPolicy of an anonymous caller asks the bucket policy system, which a bare state does not have
        let (head, body) = answer(&stack, request(Method::PUT, "/photos?policy", &[])).await;
        assert!(head.status.is_server_error(), "{}", head.status);
        assert!(body.starts_with("<?xml") && body.contains("<Error>") && body.contains("<RequestId>"), "{body}");
    }

    #[tokio::test]
    async fn the_throttle_answers_with_its_limits_and_gives_the_slot_back() {
        let (state, stack) = stack_of();
        let pool = Arc::new(RequestsPool::new(3));
        state.cfg.api_config.mu.write().requests_pool = Some(pool.clone());
        let response = stack.clone().oneshot(request(Method::GET, "/photos/cat.png", &[])).await.unwrap();
        assert_eq!(response.headers()["x-ratelimit-limit"], "3");
        drop(response);
        assert_eq!(pool.len(), 0);
    }

    #[tokio::test]
    async fn the_api_statistics_count_an_identified_request() {
        let (state, stack) = stack_of();
        let (head, _) = answer(&stack, request(Method::GET, "/photos/cat.png", &[])).await;
        let stats = state.tele.http_stats.to_server_http_stats(false);
        assert_eq!(stats.total_s3_requests.api_stats.get("GetObject"), Some(&1), "{:?} {}", stats.total_s3_requests, head.status);
        assert_eq!(stats.current_s3_requests.api_stats.get("GetObject").copied().unwrap_or(0), 0);
    }
}
