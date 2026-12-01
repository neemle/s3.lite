//! CORS of the S3 front. A request with an `Origin` header is governed by the CORS rules stored with its bucket when the
//! bucket has some (`bucket_cors`, the port of `applyBucketCors`: a preflight is answered here, 403 when no rule matches),
//! and by the global policy of the `api cors_allow_origin` setting otherwise (`tower_http` `CorsLayer`, placed inside the
//! bucket layer). Rules are read from the resident metadata only: this runs before the caller is authenticated with a
//! client-supplied bucket name, so it must never load or cache metadata.
use s3lite_services::cmd::HostPorts;
use crate::call::SharedCall;
use axum::body::Body;
use axum::extract::{Extension, Request};
use axum::middleware::Next;
use axum::response::Response;
use http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use s3lite_kernel::domain::kernel::wildcard::match_simple;
use s3lite_services::cmd::{AppState, ConfigError};
use s3lite_services::internal::bucket::cors::Config;
use std::sync::Arc;
use tower_http::cors::{AllowCredentials, AllowHeaders, AllowMethods, AllowOrigin, CorsLayer};

/// Marks a request the rules of its bucket govern (the global policy stays out of it).
#[derive(Clone)]
struct BucketGoverned;

/// What the resident metadata says about the CORS rules of the bucket.
enum Rules {
    /// The bucket has rules.
    Bucket(Arc<Config>),
    /// No rules: the global policy applies.
    Global,
    /// Metadata that cannot be trusted (not loaded yet, broken CORS document): no CORS headers at all.
    Unavailable,
}

/// The middleware of the bucket rules (outside of `global_layer`).
pub(crate) async fn bucket_cors(Extension(call): Extension<SharedCall>, mut req: Request, next: Next) -> Response {
    let Some(origin) = origin_of(req.headers()) else {
        return next.run(req).await;
    };
    match rules_of(call.state, &call.bucket()) {
        Rules::Bucket(config) => {
            req.extensions_mut().insert(BucketGoverned);
            serve_with_rules(&config, &origin, req, next).await
        }
        Rules::Global if is_preflight(&req) => next.run(req).await,
        Rules::Global => on_global_path(next.run(req).await),
        Rules::Unavailable if is_preflight(&req) => Response::new(Body::empty()),
        Rules::Unavailable => {
            req.extensions_mut().insert(BucketGoverned);
            strip_cors(next.run(req).await)
        }
    }
}

fn is_preflight(req: &Request) -> bool {
    req.method() == Method::OPTIONS && req.headers().contains_key(header::ACCESS_CONTROL_REQUEST_METHOD)
}

fn origin_of(headers: &HeaderMap) -> Option<String> {
    headers.get(header::ORIGIN).and_then(|header_value| header_value.to_str().ok()).filter(|origin| !origin.is_empty()).map(str::to_string)
}

fn rules_of(state: &AppState, bucket: &str) -> Rules {
    let sys = state.buckets.bucket_metadata_sys.read();
    if bucket.is_empty() || sys.is_none() {
        return Rules::Global;
    }
    match sys.as_ref().map(|system| system.get_resident_cors_config(bucket)) {
        Some(Ok((config, _))) => Rules::Bucket(config),
        Some(Err(error)) if s3lite_errkit::has(&error, &ConfigError::NotFound) => Rules::Global,
        _ => Rules::Unavailable,
    }
}

/// The global policy: the `CorsLayer` answered a preflight or set its headers; the exposed headers are the ones the response
/// carries (a wildcard cannot be sent along with credentials) and the `null` origin is answered with `*`.
fn on_global_path(mut resp: Response) -> Response {
    let allowed = resp.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).cloned();
    let Some(allowed) = allowed else { return resp };
    if allowed.as_bytes() == b"null" {
        resp.headers_mut().insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
        resp.headers_mut().remove(header::ACCESS_CONTROL_ALLOW_CREDENTIALS); // `*` is no answer to a credentialed request
    }
    // the identity headers are added by the envelope, outside of this layer
    let mut names: Vec<&str> = resp.headers().keys().map(HeaderName::as_str).filter(|n| !n.starts_with("access-control-")).collect();
    names.extend(["x-amz-request-id", "x-amz-id-2"]);
    HeaderValue::from_str(&names.join(", ")).into_iter().for_each(|value| {
        resp.headers_mut().insert(header::ACCESS_CONTROL_EXPOSE_HEADERS, value);
    });
    resp
}

async fn serve_with_rules(cfg: &Config, origin: &str, req: Request, next: Next) -> Response {
    let method = req.headers().get(header::ACCESS_CONTROL_REQUEST_METHOD).and_then(|header_value| header_value.to_str().ok()).unwrap_or("").to_string();
    if req.method() == Method::OPTIONS && !method.is_empty() {
        return preflight(cfg, origin, &method, req.headers());
    }
    let actual = req.method().as_str().to_string();
    let mut resp = strip_cors(next.run(req).await);
    vary(resp.headers_mut(), &[header::ORIGIN]);
    if let (Some(rule), allowed, true) = cfg.match_rule(origin, &actual) {
        origin_headers(resp.headers_mut(), &allowed, origin);
        expose(resp.headers_mut(), &rule.expose_headers);
    }
    resp
}

/// The answer to a preflight request: the headers of the first rule that matches origin, method and headers, 403 otherwise.
fn preflight(cfg: &Config, origin: &str, method: &str, req_headers: &HeaderMap) -> Response {
    let wanted = req_headers.get(header::ACCESS_CONTROL_REQUEST_HEADERS).and_then(|header_value| header_value.to_str().ok()).unwrap_or("");
    let mut resp = Response::new(Body::empty());
    vary(resp.headers_mut(), &[header::ORIGIN, header::ACCESS_CONTROL_REQUEST_METHOD, header::ACCESS_CONTROL_REQUEST_HEADERS]);
    let (rule, allowed, headers, max_age, ok) = cfg.match_preflight(origin, method, &split_and_trim(wanted));
    let (true, Some(rule)) = (ok, rule) else {
        *resp.status_mut() = StatusCode::FORBIDDEN;
        return resp;
    };
    let response_headers = resp.headers_mut();
    origin_headers(response_headers, &allowed, origin);
    set(response_headers, header::ACCESS_CONTROL_ALLOW_METHODS, &rule.allowed_methods.join(", "));
    let headers = headers.unwrap_or_default();
    if !headers.is_empty() {
        set(response_headers, header::ACCESS_CONTROL_ALLOW_HEADERS, &headers.join(", "));
    }
    expose(response_headers, &rule.expose_headers);
    if let Some(age) = max_age {
        set(response_headers, header::ACCESS_CONTROL_MAX_AGE, &age.to_string());
    }
    resp
}

/// `*` is answered as `*` without credentials, any other matching origin is echoed with credentials allowed.
fn origin_headers(headers: &mut HeaderMap, allowed: &str, origin: &str) {
    if allowed == "*" {
        set(headers, header::ACCESS_CONTROL_ALLOW_ORIGIN, "*");
        headers.remove(header::ACCESS_CONTROL_ALLOW_CREDENTIALS);
        return;
    }
    set(headers, header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
    set(headers, header::ACCESS_CONTROL_ALLOW_CREDENTIALS, "true");
}

fn expose(headers: &mut HeaderMap, names: &[String]) {
    if !names.is_empty() {
        set(headers, header::ACCESS_CONTROL_EXPOSE_HEADERS, &names.join(", "));
    }
}

fn set(headers: &mut HeaderMap, name: HeaderName, value: &str) {
    headers.extend(HeaderValue::from_str(value).ok().map(|header_value| (name, header_value)));
}

fn vary(headers: &mut HeaderMap, names: &[HeaderName]) {
    for name in names {
        headers.append(header::VARY, HeaderValue::from_str(name.as_str()).unwrap_or(HeaderValue::from_static("Origin")));
    }
}

/// The response without the CORS headers (and the `Vary` of the global policy) an inner layer may have added.
fn strip_cors(mut resp: Response) -> Response {
    let names: Vec<HeaderName> = resp.headers().keys().filter(|n| n.as_str().starts_with("access-control-")).cloned().collect();
    for name in names {
        resp.headers_mut().remove(name);
    }
    let kept: Vec<String> = resp
        .headers()
        .get_all(header::VARY)
        .iter()
        .filter_map(|header_value| header_value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .filter(|token| !token.is_empty() && !CORS_VARY.iter().any(|name| token.eq_ignore_ascii_case(name)))
        .map(str::to_string)
        .collect();
    resp.headers_mut().remove(header::VARY);
    if !kept.is_empty() {
        set(resp.headers_mut(), header::VARY, &kept.join(", "));
    }
    resp
}

/// The request headers a CORS answer varies on (the global policy adds them to `Vary`).
const CORS_VARY: [&str; 3] = ["origin", "access-control-request-method", "access-control-request-headers"];

/// A comma-separated header list as trimmed, non-empty values.
fn split_and_trim(text: &str) -> Vec<String> {
    text.split(',').map(str::trim).filter(|part| !part.is_empty()).map(str::to_string).collect()
}

/// The global policy (`api cors_allow_origin`, default `*`): the origins that match one of the patterns are echoed back
/// with credentials, any method and any requested header are allowed. A request the bucket rules govern is left alone.
pub(crate) fn global_layer(host: HostPorts<'static>) -> CorsLayer {
    let allowed = move |origin: &HeaderValue, parts: &http::request::Parts| {
        parts.extensions.get::<BucketGoverned>().is_none() && origin.to_str().is_ok_and(|origin_value| origin_allowed(host, origin_value))
    };
    CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(allowed))
        .allow_credentials(AllowCredentials::predicate(allowed))
        .allow_methods(AllowMethods::list([
            Method::GET,
            Method::PUT,
            Method::HEAD,
            Method::POST,
            Method::DELETE,
            Method::OPTIONS,
            Method::PATCH,
        ]))
        .allow_headers(AllowHeaders::mirror_request())
}

fn origin_allowed(cfg: HostPorts<'_>, origin: &str) -> bool {
    cfg.api.snapshot().get_cors_allow_origins().iter().any(|pattern| match_simple(pattern, origin))
}

#[cfg(test)]
mod tests;
