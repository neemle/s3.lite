use super::*;
use http::{HeaderName, HeaderValue, StatusCode};

fn response() -> S3Response<String> {
    S3Response::new("body".to_string())
}

#[test]
fn the_headers_a_helper_wrote_are_added_to_the_response_of_s3s() {
    let mut sink = Sink::default();
    sink.headers.insert(HeaderName::from_static("x-amz-restore"), HeaderValue::from_static("ongoing-request=\"false\""));
    assert_eq!(sink.get("x-amz-restore"), "ongoing-request=\"false\"");
    assert_eq!(sink.get("Content-Encoding"), String::new(), "a header nobody wrote is empty");

    let mut response = response();
    response.headers.insert(http::header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
    sink.apply(&mut response);
    assert_eq!(response.headers["x-amz-restore"], "ongoing-request=\"false\"");
    assert_eq!(response.headers[http::header::CONTENT_TYPE], "application/octet-stream", "what s3s derived from the output stays");
    assert!(response.status.is_none(), "a sink with no status does not change it");
    assert!(response.extensions.get::<StatusOverride>().is_none());
}

#[test]
fn a_status_the_helper_wrote_overrides_the_one_s3s_chose_and_the_front_reads_it_back() {
    let mut sink = Sink::default();
    sink.status = Some(StatusCode::OK);
    let mut response = response();
    response.status = Some(StatusCode::PARTIAL_CONTENT);
    sink.apply(&mut response);
    assert_eq!(response.status, Some(StatusCode::OK));
    assert_eq!(response.extensions.get::<StatusOverride>().map(|value| value.0), Some(StatusCode::OK));
}