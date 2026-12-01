use super::UaTransport;
use async_trait::async_trait;
use bytes::Bytes;
use http_body_util::{BodyExt, Empty};
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper};
use std::sync::Arc;

/// Answers every request with an empty 200 and keeps the user agents it saw.
#[derive(Default)]
struct Recorder(parking_lot::Mutex<Vec<String>>);

#[async_trait]
impl RoundTripper for Recorder {
    async fn round_trip_streaming(&self, request: http::Request<ReqBody>) -> anyhow::Result<http::Response<ReqBody>> {
        let agent = request.headers().get(http::header::USER_AGENT).map(|value| value.to_str().unwrap().to_string()).unwrap_or_default();
        self.0.lock().push(agent);
        Ok(http::Response::new(Empty::<Bytes>::new().map_err(|never| match never {}).boxed_unsync()))
    }
}

fn request() -> http::Request<Bytes> {
    http::Request::builder().uri("http://x/").header(http::header::USER_AGENT, "someone else").body(Bytes::new()).unwrap()
}

#[tokio::test]
async fn every_kind_of_round_trip_carries_the_configured_user_agent() {
    let recorder = Arc::new(Recorder::default());
    let transport = super::super::with_user_agent(recorder.clone(), || "s3lite/test".to_string());
    transport.round_trip(request()).await.unwrap();
    let (parts, body) = request().into_parts();
    let streamed = http::Request::from_parts(parts.clone(), Empty::<Bytes>::new().map_err(|never| match never {}).boxed_unsync());
    transport.round_trip_stream(streamed).await.unwrap();
    let streamed = http::Request::from_parts(parts, Empty::<Bytes>::new().map_err(|never| match never {}).boxed_unsync());
    transport.round_trip_streaming(streamed).await.unwrap();
    drop(body);
    assert_eq!(*recorder.0.lock(), vec!["s3lite/test"; 3]);
}

#[tokio::test]
async fn a_user_agent_that_is_no_header_value_is_an_error_for_each_kind() {
    let transport = UaTransport { ua: "bad\nagent".to_string(), rt: Arc::new(Recorder::default()) };
    let streamed = || http::Request::new(Empty::<Bytes>::new().map_err(|never| match never {}).boxed_unsync());
    assert!(transport.round_trip(request()).await.is_err());
    assert!(transport.round_trip_stream(streamed()).await.is_err());
    assert!(transport.round_trip_streaming(streamed()).await.is_err());
}
