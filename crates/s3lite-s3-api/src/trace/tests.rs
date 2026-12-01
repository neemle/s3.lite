use super::*;
use crate::call::Call;
use crate::stats::Ended;
use axum::body::Body;
use http::HeaderValue;
use s3lite_services::cmd::AppState;

fn call(host: &str) -> Call {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    let req = axum::extract::Request::builder().uri("/photos/cat.png").header("host", host).body(Body::empty()).unwrap();
    Call::begin(state, &req)
}

fn ended() -> Ended {
    Ended { started: s3lite_time::Timestamp::now(), status: 200, ttfb: Duration::from_millis(5), header_bytes: 120, in_bytes: 70, out_bytes: 400 }
}

#[test]
fn nobody_is_traced_until_a_subscriber_listens_to_the_s3_type() {
    let call = call("localhost");
    assert!(!wanted(&call), "an AppState without a trace subscriber publishes nothing");
    publish(&call, &HeaderMap::new(), &ended());
}

#[test]
fn the_port_of_the_public_address_is_not_part_of_the_traced_node_name() {
    assert_eq!(node_name(&call("localhost:443")), "localhost");
    assert_eq!(node_name(&call("localhost:80")), "localhost");
    assert_eq!(node_name(&call("[::1]:443")), "::1", "a bracketed IPv6 literal keeps its brackets only for the port");
    assert_eq!(node_name(&call("localhost:9000")), "localhost:9000", "a port that is not the default stays");
    assert_eq!(node_name(&call("localhost")), "localhost");
    assert_eq!(node_name(&call("[::1]:9000")), "[::1]:9000");
    assert_eq!(node_name(&call("a:b:443")), "a:b:443", "an address that is not a host:port pair is not cut");
}

#[test]
fn the_trace_preserves_the_original_host_when_the_ipv6_bracket_is_missing() {
    let address = "[2001:db8::1:443";

    let trace = info(&call(address), &HeaderMap::new(), &ended());

    assert_eq!(trace.node_name, address);
    assert_eq!(trace.http.unwrap().req_info.headers["host"], address);
}

#[test]
fn the_header_bytes_of_a_request_are_the_names_and_the_values_together() {
    let mut headers = HeaderMap::new();
    headers.insert(http::header::CONTENT_TYPE, HeaderValue::from_static("application/xml"));
    headers.insert(http::header::CONTENT_LENGTH, HeaderValue::from_static("12"));
    assert_eq!(header_bytes(&headers), ("content-type".len() + "application/xml".len() + "content-length".len() + "12".len()) as isize);
    assert_eq!(header_bytes(&HeaderMap::new()), 0);
}

#[test]
fn the_event_of_a_finished_request_names_the_operation_and_counts_the_bytes() {
    let call = call("photos.example.com:9000");
    let mut answer = HeaderMap::new();
    answer.insert(http::header::CONTENT_TYPE, HeaderValue::from_static("image/png"));
    let info = info(&call, &answer, &ended());
    assert_eq!(info.trace_type, admin_types::TRACE_S3);
    assert_eq!(info.func_name, "s3.Unknown", "a request that never reached the access hook has no operation yet");
    assert_eq!(info.path, "/photos/cat.png");
    assert_eq!(info.node_name, "photos.example.com:9000");
    let http = info.http.expect("the HTTP details of the call");
    assert_eq!(http.req_info.method, "GET");
    assert_eq!(http.resp_info.status_code, 200);
    assert_eq!(http.call_stats.output_bytes, 400);
    assert_eq!(http.call_stats.time_to_first_byte, Duration::from_millis(5));
    assert!(http.call_stats.input_bytes > 0, "the header bytes of the request count as input");
    assert_eq!(info.bytes, http.call_stats.input_bytes as i64 + 400);
}

#[test]
fn a_trace_keeps_the_encoded_object_separator_in_the_original_uri() {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    let request = http::Request::get("/photos/holiday%2Fcat.png?versionId=null")
        .header("host", "[::1]:443")
        .body(Body::empty())
        .unwrap();
    let call = Call::begin(state, &request);

    let trace = info(&call, &HeaderMap::new(), &ended());

    assert_eq!(trace.path, "/photos/holiday%2Fcat.png");
    assert_eq!(trace.node_name, "::1");
    let request = trace.http.unwrap().req_info;
    assert_eq!(request.path, trace.path);
    assert_eq!(request.raw_query, "versionId=null");
}

#[test]
fn the_response_of_the_traced_call_keeps_its_headers() {
    let call = call("localhost");
    let mut answer = HeaderMap::new();
    answer.insert(http::header::ETAG, HeaderValue::from_static("\"7\""));
    let http = info(&call, &answer, &ended()).http.expect("the HTTP details of the call");
    assert_eq!(http.resp_info.headers.get(http::header::ETAG).map(HeaderValue::as_bytes), Some(&b"\"7\""[..]));
    assert_eq!(http.req_info.proto, "HTTP/1.1");
    assert_eq!(http.req_info.raw_query, "");
}
