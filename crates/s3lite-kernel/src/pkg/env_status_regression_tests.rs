use super::read_remote_value;
use bytes::Bytes;
use http::StatusCode;
use reqwest::ResponseBuilderExt;
use reqwest::dns::{Name, Resolve, Resolving};
use std::future::ready;
use std::io;

const WEBHOOK_URL: &str = "https://settings.example/variables?access_token=example-token&key=S3LITE_REGION";

#[tokio::test]
async fn a_webhook_error_response_cannot_become_an_environment_value() {
    for status in [
        StatusCode::UNAUTHORIZED,
        StatusCode::SERVICE_UNAVAILABLE,
        StatusCode::FOUND,
    ] {
        let response = http::Response::builder()
            .status(status)
            .body("webhook error")
            .unwrap()
            .into();
        let error = read_remote_value(ready(Ok(response))).await.unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("environment endpoint returned HTTP {status}")
        );
    }

    let response = http::Response::new("configuration-value").into();
    assert_eq!(
        read_remote_value(ready(Ok(response))).await.unwrap(),
        "configuration-value"
    );
}

struct UnavailableResolver;

impl Resolve for UnavailableResolver {
    fn resolve(&self, _: Name) -> Resolving {
        Box::pin(ready(Err(Box::new(io::Error::new(
            io::ErrorKind::NotFound,
            "webhook host did not resolve",
        )) as _)))
    }
}

#[tokio::test]
async fn webhook_connection_errors_keep_the_cause_without_query_credentials() {
    let client = reqwest::Client::builder()
        .no_proxy()
        .dns_resolver(UnavailableResolver)
        .build()
        .unwrap();
    let error = read_remote_value(client.get(WEBHOOK_URL).send()).await.unwrap_err();
    assert!(error.downcast_ref::<reqwest::Error>().unwrap().is_connect());
    assert!(error.chain().any(|cause| cause.to_string() == "webhook host did not resolve"));
    assert_eq!(error.to_string(), "error sending request");
    assert!(!format!("{error:?}").contains("example-token"));
}

#[tokio::test]
async fn webhook_body_errors_keep_the_cause_without_query_credentials() {
    let frames = [Ok(Bytes::from_static(b"partial")), Err(io::Error::from(io::ErrorKind::ConnectionReset))];
    let response = http::Response::builder()
        .url(WEBHOOK_URL.parse().unwrap())
        .body(reqwest::Body::wrap_stream(futures::stream::iter(frames)))
        .unwrap()
        .into();

    let error = read_remote_value(ready(Ok(response))).await.unwrap_err();
    assert!(error.downcast_ref::<reqwest::Error>().unwrap().is_decode());
    assert!(error.chain().filter_map(|cause| cause.downcast_ref::<io::Error>()).any(|cause| cause.kind() == io::ErrorKind::ConnectionReset));
    assert_eq!(error.to_string(), "error decoding response body");
    assert!(!format!("{error:?}").contains("example-token"));
}

#[tokio::test]
async fn an_environment_endpoint_that_is_not_listening_fails_as_a_connect_error() {
    let error = super::fetch_remote("http://127.0.0.1:1/variables?key=S3LITE_REGION".to_owned(), "token".to_owned(), None).await.unwrap_err();

    assert!(error.downcast_ref::<reqwest::Error>().unwrap().is_connect(), "{error}");
    assert_eq!(error.to_string(), "error sending request");
}
