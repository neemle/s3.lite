use super::*;
use http::StatusCode;

#[tokio::test]
async fn a_panic_that_is_not_a_missing_service_is_an_internal_error_document() {
    for payload in [
        Box::new("a message".to_string()) as Box<dyn Any + Send>,
        Box::new("a static message"),
        Box::new(7u32),
    ] {
        let reply = panicked(payload);
        assert_eq!(reply.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let body = axum::body::to_bytes(reply.into_body(), 1 << 16).await.expect("body");
        assert!(String::from_utf8_lossy(&body).contains("<Code>InternalError</Code>"));
    }
}

#[tokio::test]
async fn a_missing_service_is_a_service_unavailable_document() {
    let missing = s3lite_services::cmd::NotInitialized::of::<u8>();
    let reply = panicked(Box::new(missing));
    assert_eq!(reply.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn losing_the_request_body_before_s3s_can_respond_returns_an_internal_error_document() {
    use crate::ctx::Prepared;
    use crate::doubles_tests::{ScriptedObjects, headers, request};
    use bytes::Bytes;
    use http::Method;
    use tower::ServiceExt as _;

    let uri = "/records/archive.csv?select&select-type=2";
    let (setup, objects) = request("SelectObjectContent", ("records", "archive.csv"), Method::POST, uri, headers(&[]), (), ScriptedObjects::default());
    let state = Prepared::of(&setup.extensions).state;
    let body = Body::from_stream(futures::stream::iter([Err::<Bytes, _>(std::io::Error::from(std::io::ErrorKind::ConnectionReset))]));
    let request = Request::post(uri).header("host", "s3.example").header("content-type", "application/xml")
        .header("content-length", 100).body(body).unwrap();

    let response = build(state, crate::front::service(state)).oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    assert!(String::from_utf8_lossy(&body).contains("<Code>InternalError</Code>"));
    assert!(objects.asked().is_empty());
}

#[tokio::test]
async fn a_service_error_without_an_s3_response_becomes_internal_error_xml() {
    let error = std::io::Error::new(std::io::ErrorKind::ConnectionReset, "client disconnected");
    let failure = s3s::HttpError::from_std_error(Box::new(error));

    let response = finish_reply(Err(failure));

    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    assert!(String::from_utf8_lossy(&body).contains("<Code>InternalError</Code>"));
}
