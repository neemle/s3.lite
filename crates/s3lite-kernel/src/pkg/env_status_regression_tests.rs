use super::read_remote_value;
use http::StatusCode;
use std::future::ready;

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
