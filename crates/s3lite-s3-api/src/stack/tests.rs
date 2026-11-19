use super::*;
use http::StatusCode;

#[tokio::test]
async fn a_panic_that_is_not_a_missing_service_is_an_internal_error_document() {
    for payload in [Box::new("a message".to_string()) as Box<dyn Any + Send>, Box::new("a static message"), Box::new(7u32)] {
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
