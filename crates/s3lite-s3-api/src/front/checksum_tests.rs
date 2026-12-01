use super::*;
use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, headers, request_with_metadata};
use axum::body::Body;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use http::{Method, StatusCode};
use md5::{Digest as _, Md5};
use s3lite_services::internal::bucket::object::lock::Retention;
use s3lite_types::cmd::BucketInfo;
use std::sync::Arc;

const URI: &str = "/records/document?legal-hold";
const HOLD: &str = "<LegalHold><Status>ON</Status></LegalHold>";

fn stack_with_locked_bucket() -> (Stack, Arc<ScriptedObjects>) {
    let (request, objects, _) = request_with_metadata(
        "PutObjectLegalHold",
        ("records", "document"),
        Method::PUT,
        URI,
        headers(&[]),
        (),
        ScriptedObjects {
            bucket: Some(BucketInfo::default()),
            ..Default::default()
        },
        ScriptPolicy::default(),
        ScriptMetadata {
            object_lock_retention: Some(Retention {
                lock_enabled: true,
                ..Default::default()
            }),
            ..Default::default()
        },
    );
    let state = Prepared::of(&request.extensions).state;
    (stack::build(state, service(state)), objects)
}

fn request(method: Method, uri: &str, xml: &'static str, digest: &[u8]) -> http::Request<Body> {
    http::Request::builder()
        .method(method)
        .uri(uri)
        .header(http::header::HOST, "localhost:9000")
        .header(http::header::CONTENT_TYPE, "application/xml")
        .header(http::header::CONTENT_LENGTH, xml.len())
        .header("content-md5", STANDARD.encode(digest))
        .body(Body::from(xml))
        .unwrap()
}

#[tokio::test]
async fn legal_hold_refuses_a_changed_body_before_writing_metadata() {
    let (stack, objects) = stack_with_locked_bucket();
    let digest = Md5::digest(b"<LegalHold><Status>OFF</Status></LegalHold>");

    let response = stack.oneshot(request(Method::PUT, URI, HOLD, &digest)).await.unwrap();
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 1024).await.unwrap();
    let xml = std::str::from_utf8(&body).unwrap();

    assert_eq!(status, StatusCode::BAD_REQUEST, "{xml}");
    assert!(xml.contains("<Code>BadDigest</Code>"), "{xml}");
    assert_eq!(objects.asked(), ["get_bucket_info records"]);
}

#[tokio::test]
async fn legal_hold_with_a_matching_body_digest_reaches_storage() {
    let (stack, objects) = stack_with_locked_bucket();
    let digest = Md5::digest(HOLD.as_bytes());

    let response = stack.oneshot(request(Method::PUT, URI, HOLD, &digest)).await.unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        objects.asked(),
        ["get_bucket_info records", "put_object_metadata records document"]
    );
}

#[tokio::test]
async fn retention_and_multi_object_delete_refuse_a_changed_xml_body() {
    for (method, uri, xml, original) in [
        (
            Method::PUT,
            "/records/document?retention",
            "<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>2099-02-01T00:00:00Z</RetainUntilDate></Retention>",
            "<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>2099-01-01T00:00:00Z</RetainUntilDate></Retention>",
        ),
        (
            Method::POST,
            "/records?delete",
            "<Delete><Object><Key>second</Key></Object></Delete>",
            "<Delete><Object><Key>first</Key></Object></Delete>",
        ),
    ] {
        let (stack, objects) = stack_with_locked_bucket();
        let digest = Md5::digest(original.as_bytes());

        let response = stack.oneshot(request(method, uri, xml, &digest)).await.unwrap();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), 1024).await.unwrap();
        let error = std::str::from_utf8(&body).unwrap();

        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri} {error}");
        assert!(error.contains("<Code>BadDigest</Code>"), "{uri} {error}");
        assert!(objects.asked().is_empty());
    }
}
