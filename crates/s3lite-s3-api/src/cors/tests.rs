use super::*;
use axum::body::Body;
use s3lite_services::cmd::AppState;

fn response(pairs: &[(&str, &str)]) -> Response {
    let mut resp = Response::new(Body::empty());
    for (name, value) in pairs {
        resp.headers_mut().append(HeaderName::from_bytes(name.as_bytes()).unwrap(), HeaderValue::from_str(value).unwrap());
    }
    resp
}

fn request(method: Method, headers: &[(&str, &str)]) -> Request {
    let mut builder = axum::extract::Request::builder().method(method).uri("/");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    builder.body(Body::empty()).unwrap()
}

#[test]
fn only_a_non_empty_utf8_origin_starts_the_cors_path() {
    assert_eq!(origin_of(&request(Method::GET, &[("origin", "http://a.example")]).headers().clone()).as_deref(), Some("http://a.example"));
    assert_eq!(origin_of(&request(Method::GET, &[]).headers().clone()), None, "no Origin: no CORS at all");
    assert_eq!(origin_of(&request(Method::GET, &[("origin", "")]).headers().clone()), None, "an empty Origin is not a CORS request");
    let mut headers = HeaderMap::new();
    headers.insert(header::ORIGIN, HeaderValue::from_bytes(b"http://a.example\xFF").unwrap());
    assert_eq!(origin_of(&headers), None, "an Origin that is not UTF-8 cannot be matched against a rule");
}

#[test]
fn a_preflight_is_options_with_the_method_it_asks_about() {
    assert!(is_preflight(&request(Method::OPTIONS, &[("origin", "http://a.example"), ("access-control-request-method", "PUT")])));
    assert!(!is_preflight(&request(Method::OPTIONS, &[("origin", "http://a.example")])));
    assert!(!is_preflight(&request(Method::PUT, &[("origin", "http://a.example"), ("access-control-request-method", "PUT")])));
}

#[test]
fn the_list_of_requested_headers_is_trimmed_and_empties_are_dropped() {
    assert_eq!(split_and_trim(" Content-Type, x-amz-foo ,, "), vec!["Content-Type".to_string(), "x-amz-foo".to_string()]);
    assert!(split_and_trim("").is_empty());
    assert!(split_and_trim(",,,").is_empty());
}

#[test]
fn a_wildcard_origin_is_sent_without_credentials_and_any_other_origin_with_them() {
    let mut headers = HeaderMap::new();
    origin_headers(&mut headers, "*", "http://a.example");
    assert_eq!(headers.get(header::ACCESS_CONTROL_ALLOW_ORIGIN).map(HeaderValue::as_bytes), Some(&b"*"[..]));
    assert!(!headers.contains_key(header::ACCESS_CONTROL_ALLOW_CREDENTIALS), "`*` and credentials are never sent together");

    let mut echoed = HeaderMap::new();
    origin_headers(&mut echoed, "http://a.example", "http://a.example");
    assert_eq!(echoed.get(header::ACCESS_CONTROL_ALLOW_ORIGIN).map(HeaderValue::as_bytes), Some(&b"http://a.example"[..]));
    assert_eq!(echoed.get(header::ACCESS_CONTROL_ALLOW_CREDENTIALS).map(HeaderValue::as_bytes), Some(&b"true"[..]));
}

#[test]
fn the_exposed_headers_are_written_only_when_there_are_any() {
    let mut headers = HeaderMap::new();
    expose(&mut headers, &[listed("x-amz-foo"), listed("x-amz-bar")]);
    assert_eq!(headers.get(header::ACCESS_CONTROL_EXPOSE_HEADERS).map(HeaderValue::as_bytes), Some(&b"x-amz-foo, x-amz-bar"[..]));
    let mut quiet = HeaderMap::new();
    expose(&mut quiet, &[]);
    assert!(!quiet.contains_key(header::ACCESS_CONTROL_EXPOSE_HEADERS));
}

fn listed(name: &str) -> String {
    name.to_string()
}

#[test]
fn a_header_value_that_cannot_be_written_is_not_written_at_all() {
    let mut headers = HeaderMap::new();
    set(&mut headers, header::VARY, "Origin");
    set(&mut headers, header::ACCESS_CONTROL_EXPOSE_HEADERS, "bad\nvalue");
    assert_eq!(headers.get(header::VARY).map(HeaderValue::as_bytes), Some(&b"Origin"[..]));
    assert!(!headers.contains_key(header::ACCESS_CONTROL_EXPOSE_HEADERS), "a value with a newline would break the response framing");
}

#[test]
fn every_header_the_answer_varies_on_is_announced() {
    let mut headers = HeaderMap::new();
    vary(&mut headers, &[header::ORIGIN, header::ACCESS_CONTROL_REQUEST_METHOD]);
    let varied: Vec<&str> = headers.get_all(header::VARY).iter().map(HeaderValue::as_bytes).map(|v| std::str::from_utf8(v).unwrap()).collect();
    assert_eq!(varied, vec!["origin", "access-control-request-method"], "a header name is announced in its canonical lower case");
}

#[test]
fn the_cors_headers_of_an_inner_layer_are_removed_and_the_other_vary_tokens_survive() {
    let mut resp = response(&[
        ("access-control-allow-origin", "http://a.example"),
        ("access-control-expose-headers", "x-amz-foo"),
        ("vary", "Origin, Accept-Encoding"),
        ("vary", "Access-Control-Request-Method,Cache-Control"),
    ]);
    resp = strip_cors(resp);
    assert!(!resp.headers().contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));
    assert!(!resp.headers().contains_key(header::ACCESS_CONTROL_EXPOSE_HEADERS));
    let varied: Vec<&str> = resp.headers().get_all(header::VARY).iter().map(HeaderValue::as_bytes).map(|v| std::str::from_utf8(v).unwrap()).collect();
    assert_eq!(varied, vec!["Accept-Encoding, Cache-Control"]);
}

#[test]
fn a_response_with_no_cors_and_no_vary_stays_as_it_is() {
    let stripped = strip_cors(response(&[("content-type", "application/xml")]));
    assert_eq!(stripped.headers().len(), 1);
}

#[test]
fn the_null_origin_of_the_global_policy_becomes_a_wildcard_and_loses_credentials() {
    let mut resp = response(&[("access-control-allow-origin", "null"), ("access-control-allow-credentials", "true")]);
    resp = on_global_path(resp);
    assert_eq!(resp.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).map(HeaderValue::as_bytes), Some(&b"*"[..]));
    assert!(!resp.headers().contains_key(header::ACCESS_CONTROL_ALLOW_CREDENTIALS));
    assert_eq!(resp.headers().get(header::ACCESS_CONTROL_EXPOSE_HEADERS).map(HeaderValue::as_bytes), Some(&b"x-amz-request-id, x-amz-id-2"[..]), "the identity headers are added outside this layer");
}

#[test]
fn the_exposed_headers_of_the_global_policy_are_the_headers_of_the_response() {
    let mut resp = response(&[("access-control-allow-origin", "http://a.example"), ("etag", "\"7\""), ("content-type", "image/png")]);
    resp = on_global_path(resp);
    let exposed = resp.headers().get(header::ACCESS_CONTROL_EXPOSE_HEADERS).expect("exposed headers").to_str().unwrap().to_string();
    assert!(exposed.contains("etag") && exposed.contains("content-type") && exposed.contains("x-amz-request-id"), "{exposed}");
    assert!(!exposed.contains("access-control-allow-origin"), "a CORS header is never announced as exposed");
}

#[test]
fn a_response_the_global_policy_did_not_answer_is_left_alone() {
    let resp = response(&[("content-type", "application/xml")]);
    assert_eq!(on_global_path(resp).headers().len(), 1);
}

#[test]
fn without_a_metadata_system_no_bucket_rules_can_govern_a_request() {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    assert!(matches!(rules_of(state, ""), Rules::Global));
    assert!(matches!(rules_of(state, "photos"), Rules::Global), "the metadata system is not loaded yet");
}

#[test]
fn the_default_global_policy_allows_any_origin() {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    let host = state.host_ports();
    assert!(origin_allowed(host, "http://a.example"), "the default of `cors_allow_origin` is `*`");
    let _layer = global_layer(host);
}