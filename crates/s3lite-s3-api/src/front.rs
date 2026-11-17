//! The front service: s3s behind the hyper-level hook of the old server, plus the response headers the old middleware
//! chain adds to every reply (request id, security headers).
use crate::access::{IamAccess, IamAuth};
use crate::ctx::RequestId;
use crate::reply::StatusOverride;
use crate::s3::Adapter;
use crate::{post_fields, raw_body, slice};
use futures::future::BoxFuture;
use http::{HeaderMap, HeaderName, HeaderValue};
use http_body_util::BodyExt;
use s3lite_http::internal::http::{FrontBody, FrontService};
use s3lite_kernel::domain::kernel::miscutil::UTCNow;
use s3lite_services::cmd::{app, mustGetRequestID};
use s3s::service::{S3Service, S3ServiceBuilder};

pub(crate) struct S3Front {
    service: S3Service,
}

impl S3Front {
    pub(crate) fn new() -> S3Front {
        let mut b = S3ServiceBuilder::new(Adapter);
        b.set_auth(IamAuth);
        b.set_access(IamAccess);
        S3Front { service: b.build() }
    }
}

type Incoming = hyper::Request<hyper::body::Incoming>;

impl FrontService for S3Front {
    fn claims(&self, req: &Incoming) -> bool {
        slice::claims(req.method(), req.uri(), req.headers())
    }

    fn serve(&self, mut req: Incoming) -> BoxFuture<'static, hyper::Response<FrontBody>> {
        let service = self.service.clone();
        let id = mustGetRequestID(UTCNow());
        req.extensions_mut().insert(RequestId(id.clone()));
        Box::pin(async move {
            let res = dispatch(service, req).await;
            match res {
                Ok(resp) => {
                    let (mut head, body) = resp.into_parts();
                    decorate(&mut head.headers, &id);
                    apply_status_override(&mut head);
                    let body = body.map_err(std::io::Error::other).boxed_unsync();
                    hyper::Response::from_parts(head, body)
                }
                Err(e) => failure(&e.to_string()),
            }
        })
    }
}

type Reply = Result<s3s::HttpResponse, s3s::HttpError>;

/// A browser form upload goes through `post_fields` first (the text fields of the form are parked in the request for the
/// operation), a lifecycle or CORS document through `raw_body` (its bytes are parked for the digest check), every other
/// request straight into s3s.
async fn dispatch(mut service: S3Service, req: Incoming) -> Reply {
    if let Some(boundary) = post_fields::boundary_of(&req) {
        return tower::Service::call(&mut service, post_fields::capture(req, &boundary).await).await;
    }
    if raw_body::wants(&req) {
        return tower::Service::call(&mut service, raw_body::capture(req).await).await;
    }
    <S3Service as hyper::service::Service<Incoming>>::call(&service, req).await
}

/// The status the operation asked for through `Sink::apply` (the typed outputs of s3s cannot carry it).
fn apply_status_override(head: &mut http::response::Parts) {
    if let Some(StatusOverride(status)) = head.extensions.get::<StatusOverride>().copied() {
        head.status = status;
    }
}

fn failure(msg: &str) -> hyper::Response<FrontBody> {
    let body = http_body_util::Full::new(bytes::Bytes::from(msg.to_string())).map_err(|never| match never {});
    let mut resp = hyper::Response::new(body.boxed_unsync());
    *resp.status_mut() = http::StatusCode::INTERNAL_SERVER_ERROR;
    resp
}

/// What the old `addCustomHeadersMiddleware` sets on every response.
fn decorate(h: &mut HeaderMap, request_id: &str) {
    put(h, "x-amz-request-id", request_id);
    put(h, "server", s3lite_services::cmd::SrvStoreName);
    put(h, "x-s3lite-front", "s3s"); // hybrid phase only: tells a request served by s3s from one of the old router
    put(h, "x-xss-protection", "1; mode=block");
    put(h, "x-content-type-options", "nosniff");
    put(h, "strict-transport-security", "max-age=31536000; includeSubDomains");
    let host_id = app().rt.local_node_name_hex.read().clone();
    if !host_id.is_empty() {
        put(h, "x-amz-id-2", &host_id);
    }
}

fn put(h: &mut HeaderMap, name: &'static str, value: &str) {
    if let Ok(v) = HeaderValue::from_str(value) {
        h.insert(HeaderName::from_static(name), v);
    }
}
