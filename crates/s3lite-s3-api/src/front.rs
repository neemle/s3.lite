//! The front service: the s3s service and the tower stack around it (`stack`) behind the hyper-level hook of the old
//! server. The service decides which requests it answers (`slice`); the stack gives them the cross-cutting behaviour the old
//! middleware chain gave every request (request id, headers, CORS, throttling, statistics, audit, panic recovery).
use crate::access::{IamAccess, IamAuth};
use crate::s3::Adapter;
use crate::s3conf::{self, Domains, StrictNames};
use crate::slice;
use crate::stack::{self, Stack};
use crate::vhost;
use futures::future::BoxFuture;
use http_body_util::BodyExt;
use s3lite_http::internal::http::{FrontBody, FrontService};
use s3lite_services::cmd::AppState;
use s3s::service::{S3Service, S3ServiceBuilder};
use tower::ServiceExt;

pub(crate) struct S3Front {
    stack: Stack,
    state: &'static AppState,
}

impl S3Front {
    pub(crate) fn new(state: &'static AppState) -> S3Front {
        S3Front { stack: stack::build(state, service(state)), state }
    }
}

/// The s3s service: our credential lookup and authorization, the settings of the server, the bucket-name rules and the
/// virtual-host domains of the deployment.
pub(crate) fn service(state: &'static AppState) -> S3Service {
    let mut b = S3ServiceBuilder::new(Adapter);
    b.set_auth(IamAuth { state });
    b.set_access(IamAccess { state });
    b.set_config(s3conf::config());
    b.set_validation(StrictNames);
    if let Some(hosts) = Domains::of(&state.rt.domain_names.read()) {
        b.set_host(hosts);
    }
    b.build()
}

type Incoming = hyper::Request<hyper::body::Incoming>;

impl FrontService for S3Front {
    fn claims(&self, req: &Incoming) -> bool {
        let domains = self.state.rt.domain_names.read();
        let uri = vhost::path_style(req.uri(), req.headers(), &domains);
        slice::claims(req.method(), uri.as_ref().unwrap_or(req.uri()), req.headers())
    }

    fn serve(&self, req: Incoming) -> BoxFuture<'static, hyper::Response<FrontBody>> {
        let stack = self.stack.clone();
        Box::pin(async move {
            let resp = match stack.oneshot(req.map(axum::body::Body::new)).await {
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
    use s3lite_services::cmd::{errorCodeMapExt, requestsPool, validSSEReplicationHeaders};
    use s3lite_types::reloc::api_errors::{errorCodes, ErrInvalidResourceName};
    use s3lite_types::reloc::reserved::ReservedMetadataPrefix;
    use std::sync::Arc;

    /// The stack over a state that has no services installed: what is answered before an operation runs (headers,
    /// validity, CORS, throttling) is exactly what the layers do.
    fn stack_of() -> (&'static AppState, Stack) {
        let state: &'static AppState = Box::leak(Box::new(AppState::new()));
        (state, stack::build(state, service(state)))
    }

    fn request(method: Method, uri: &str, headers: &[(&str, &str)]) -> Request {
        let mut b = Request::builder().method(method).uri(uri).header(header::HOST, "localhost:9000");
        for (k, v) in headers {
            b = b.header(*k, *v);
        }
        b.body(Body::empty()).unwrap()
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
        let code = errorCodes.ToAPIErr(ErrInvalidResourceName).Code;
        assert!(body.contains(&format!("<Code>{code}</Code>")), "{body}");
        assert_eq!(state.tele.http_stats.rejectedRequestsInvalid.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_reserved_metadata_header_is_refused() {
        let (_, stack) = stack_of();
        let name = format!("{ReservedMetadataPrefix}Anything");
        let (head, body) = answer(&stack, request(Method::PUT, "/photos/cat.png", &[(name.as_str(), "x")])).await;
        assert_eq!(head.status, StatusCode::BAD_REQUEST);
        assert!(body.contains("<Code>InvalidArgument</Code>"), "{body}");
    }

    #[tokio::test]
    async fn a_replication_header_does_not_excuse_a_reserved_one() {
        let (_, stack) = stack_of();
        let replica = validSSEReplicationHeaders.keys().next().unwrap().clone();
        let reserved = format!("{ReservedMetadataPrefix}Anything");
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
        let pool = Arc::new(requestsPool::new(3));
        state.cfg.api_config.mu.write().requestsPool = Some(pool.clone());
        let resp = stack.clone().oneshot(request(Method::GET, "/photos/cat.png", &[])).await.unwrap();
        assert_eq!(resp.headers()["x-ratelimit-limit"], "3");
        drop(resp);
        assert_eq!(pool.len(), 0);
    }

    #[tokio::test]
    async fn the_api_statistics_count_an_identified_request() {
        let (state, stack) = stack_of();
        let (head, _) = answer(&stack, request(Method::GET, "/photos/cat.png", &[])).await;
        let stats = state.tele.http_stats.toServerHTTPStats(false);
        assert_eq!(stats.TotalS3Requests.APIStats.get("GetObject"), Some(&1), "{:?} {}", stats.TotalS3Requests, head.status);
        assert_eq!(stats.CurrentS3Requests.APIStats.get("GetObject").copied().unwrap_or(0), 0);
    }
}
