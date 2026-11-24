//! The tower stack around the s3s service. From the outside in:
//! the envelope (call record, identity headers, closing work), the security headers, panic recovery (an S3 `InternalError`
//! document), the CORS of the bucket rules and of the global policy, the request guard (limits and validity), the API
//! throttle, the upload forwarding, and the endpoint that hands the request to s3s.
use crate::{post_fields, raw_body};
use crate::reply::{StatusOverride, XmlDocument};
use crate::{cors, envelope, errdoc, forward, guard, throttle};
use axum::body::Body;
use axum::extract::Request;
use axum::middleware::{from_fn, from_fn_with_state};
use axum::response::Response;
use http::{HeaderName, HeaderValue};
use s3lite_services::cmd::AppState;
use s3lite_services::internal::logger;
use s3lite_types::reloc::api_errors::{ERR_INTERNAL_ERROR, ERR_MALFORMED_POST_REQUEST, ERR_SERVER_NOT_INITIALIZED};
use s3s::service::S3Service;
use std::any::Any;
use std::convert::Infallible;
use tower::util::BoxCloneSyncService;
use tower::{service_fn, ServiceBuilder};
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::set_header::SetResponseHeaderLayer;

pub(crate) type Stack = BoxCloneSyncService<Request, Response, Infallible>;

pub(crate) fn build(state: &'static AppState, service: S3Service) -> Stack {
    let endpoint = service_fn(move |req: Request| {
        let service = service.clone();
        async move { Ok::<_, Infallible>(call_s3(service, req).await) }
    });
    let stack = ServiceBuilder::new()
        .layer(from_fn_with_state(state, envelope::envelope))
        .layer(header_layer("x-xss-protection", "1; mode=block")) // prevents against XSS attacks
        .layer(header_layer("x-content-type-options", "nosniff")) // prevents mime-sniffing
        .layer(header_layer("strict-transport-security", "max-age=31536000; includeSubDomains")) // HSTS
        .layer(CatchPanicLayer::custom(panicked as fn(Box<dyn Any + Send>) -> Response))
        .layer(from_fn(cors::bucket_cors))
        .layer(cors::global_layer(state.host_ports()))
        .layer(from_fn(guard::guard))
        .layer(from_fn(throttle::throttle))
        .layer(from_fn(forward::forward_uploads))
        .service(endpoint);
    BoxCloneSyncService::new(stack)
}

fn header_layer(name: &'static str, value: &'static str) -> SetResponseHeaderLayer<HeaderValue> {
    SetResponseHeaderLayer::overriding(HeaderName::from_static(name), HeaderValue::from_static(value))
}

/// The request goes to s3s; a browser form upload goes through `post_fields` first (the text fields of the form are
/// parked in the request for the operation), a lifecycle or CORS document through `raw_body` (its bytes are parked for the
/// digest check).
async fn call_s3(service: S3Service, req: Request) -> Response {
    let reply = if let Some(boundary) = post_fields::boundary_of(&req) {
        let form = post_fields::capture(req, &boundary).await;
        if post_fields::has_control_character(&form) {
            return errdoc::of_code(ERR_MALFORMED_POST_REQUEST);
        }
        serve_s3(service, form).await
    } else if raw_body::wants(&req) {
        serve_s3(service, raw_body::capture(req).await).await
    } else {
        serve_s3(service, req).await
    };
    match reply {
        Ok(resp) => response_of(resp),
        Err(error) => failed(&error),
    }
}

type Reply = Result<s3s::HttpResponse, s3s::HttpError>;

async fn serve_s3<B>(mut service: S3Service, req: http::Request<B>) -> Reply
where
    B: hyper::body::Body<Data = bytes::Bytes> + Send + 'static,
    B::Error: std::error::Error + Send + Sync + 'static,
{
    tower::Service::call(&mut service, req).await
}

/// The response of s3s; the status the operation asked for through `Sink::apply` (the typed outputs of s3s cannot carry it).
fn response_of(resp: s3s::HttpResponse) -> Response {
    let (mut parts, body) = resp.into_parts();
    if let Some(StatusOverride(status)) = parts.extensions.get::<StatusOverride>().copied() {
        parts.status = status;
    }
    match parts.extensions.remove::<XmlDocument>() {
        Some(XmlDocument(document)) => {
            parts.headers.insert(http::header::CONTENT_LENGTH, HeaderValue::from(document.len()));
            Response::from_parts(parts, Body::from(document))
        }
        None => Response::from_parts(parts, Body::new(body)),
    }
}

/// s3s failed in a way that has no S3 error (a broken connection while it read the body).
fn failed(error: &s3s::HttpError) -> Response {
    logger::info(&format!("s3s failed: {error}"), &[]);
    errdoc::of_code(ERR_INTERNAL_ERROR)
}

/// A panic of a handler: logged with its backtrace, answered as an S3 `InternalError` (a service that is not installed
/// yet is a 503 `ServerNotInitialized`, as in the old chain).
fn panicked(payload: Box<dyn Any + Send>) -> Response {
    if let Some(not_ready) = s3lite_services::cmd::NotInitialized::from_payload(payload.as_ref()) {
        logger::info(&format!("request refused: {not_ready}"), &[]);
        return errdoc::of_code(ERR_SERVER_NOT_INITIALIZED);
    }
    let text = payload.downcast_ref::<String>().cloned().or_else(|| payload.downcast_ref::<&str>().map(|text| (*text).to_string()));
    let stack = std::backtrace::Backtrace::force_capture();
    logger::error(&format!("panic: {}\n{stack}", text.unwrap_or_default()), &[]);
    errdoc::of_code(ERR_INTERNAL_ERROR)
}

#[cfg(test)]
mod tests;
