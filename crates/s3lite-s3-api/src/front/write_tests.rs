use super::{service, stack};
use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptedObjects, request};
use axum::body::Body;
use http::{HeaderMap, Method, StatusCode};
use s3lite_services::cmd::new_bucket_sse_config_sys;
use std::sync::Arc;
use tower::ServiceExt;

async fn reject_malformed_payload_digest(uri: &str) {
    let (setup, objects) = request(
        "PutObject",
        ("records", "document"),
        Method::PUT,
        uri,
        HeaderMap::new(),
        (),
        ScriptedObjects::default(),
    );
    let state = Prepared::of(&setup.extensions).state;
    let encryption = new_bucket_sse_config_sys(&state.buckets.bucket_metadata_sys);
    *state.buckets.bucket_sse_config_sys.write() = Some(Arc::new(*encryption));
    let stack = stack::build(state, service(state));
    let payload = "record";
    let request = http::Request::builder()
        .method(Method::PUT)
        .uri(uri)
        .header(http::header::HOST, "localhost:9000")
        .header(http::header::CONTENT_LENGTH, payload.len())
        .header("x-amz-content-sha256", "invalid-digest")
        .body(Body::from(payload))
        .unwrap();

    let response = stack.oneshot(request).await.unwrap();
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    let xml = std::str::from_utf8(&body).unwrap();

    assert_eq!(status, StatusCode::BAD_REQUEST, "{xml}");
    assert!(xml.contains("<Code>XAmzContentSHA256Mismatch</Code>"), "{xml}");
    assert!(!objects.asked().iter().any(|call| call.starts_with("put_object")));
}

#[tokio::test]
async fn put_object_rejects_a_malformed_payload_digest() {
    reject_malformed_payload_digest("/records/document").await;
}

#[tokio::test]
async fn upload_part_rejects_a_malformed_payload_digest() {
    reject_malformed_payload_digest("/records/document?partNumber=1&uploadId=upload").await;
}
