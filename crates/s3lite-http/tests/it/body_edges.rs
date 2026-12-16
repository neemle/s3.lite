//! Bodies on their way through the adapters: streamed from a reader, empty, failing, or of unknown length.
use crate::common::{app, reply, serve};
use s3lite_http::internal::handlers;
use s3lite_http::internal::http::{self as x, hdr, RoundTripper, Transport};
use s3lite_http::internal::rest::{self, RequestBody, RestCall};
use s3lite_tlskit::TlsConfig;
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// Answers with the method and the body it received.
fn echo() -> axum::Router {
    app(|request| async move {
        let body = axum::body::to_bytes(request.into_body(), 1 << 20).await.unwrap_or_default();
        reply(200, &String::from_utf8_lossy(&body))
    })
}

struct FailingReader;

impl Read for FailingReader {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("source failed"))
    }
}

fn read_all(mut body: Box<dyn s3lite_kernel::internal::ioutil::IoReadCloser + Send>) -> String {
    let mut text = String::new();
    body.read_to_string(&mut text).unwrap();
    body.close().unwrap();
    text
}

#[tokio::test]
async fn a_reader_of_unknown_length_is_streamed_and_its_failure_is_the_call_s() {
    let (server, address) = serve(echo()).await;
    let adapter = Arc::new(x::RestAdapter(Arc::new(Transport::default())));
    let base = url::Url::parse(&format!("http://{address}")).unwrap();
    let client = Arc::new(rest::new_client(&base, adapter, None));
    let none = HashMap::new();
    let sent = RequestBody::Reader(Box::new(rest::NopCloser(Cursor::new(b"streamed".to_vec()))));
    let answer = client.call(&CancellationToken::new(), RestCall::new("/", &none).with_body(Some(sent), -1)).await.unwrap();
    assert_eq!(read_all(answer), "streamed");
    let failing = RequestBody::Reader(Box::new(rest::NopCloser(FailingReader)));
    let error = client.call(&CancellationToken::new(), RestCall::new("/", &none).with_body(Some(failing), -1)).await.err().unwrap();
    assert!(format!("{error:#}").contains("source failed"), "{error:#}");
    server.shutdown().unwrap();
}

struct ClosingPeer;

#[async_trait::async_trait]
impl rest::RoundTripper for ClosingPeer {
    async fn round_trip(&self, mut request: rest::HttpRequest) -> anyhow::Result<rest::HttpResponse> {
        request.body.as_mut().unwrap().close()?;
        let body = Box::new(rest::NopCloser(FailingReader));
        Ok(rest::HttpResponse { status: "200 OK".into(), status_code: 200, header: http::HeaderMap::new(), body })
    }
}

#[tokio::test]
async fn an_empty_body_closes_and_a_broken_answer_is_read_as_its_error() {
    let base = url::Url::parse("http://node1:9000").unwrap();
    let client = Arc::new(rest::new_client(&base, Arc::new(ClosingPeer), None));
    let none = HashMap::new();
    let empty = RequestBody::Buffer(bytes::Bytes::new());
    let mut answer = client.call(&CancellationToken::new(), RestCall::new("/", &none).with_body(Some(empty), -1)).await.unwrap();
    let error = answer.read_to_string(&mut String::new()).unwrap_err();
    assert_eq!(error.to_string(), "source failed");
}

#[tokio::test]
async fn a_forwarded_body_of_unknown_length_arrives_whole() {
    let (server, address) = serve(echo()).await;
    let forwarder = handlers::new_forwarder(handlers::Forwarder::default());
    let chunks = futures::stream::iter(["in ", "parts"].map(Ok::<_, std::io::Error>));
    let request = http::Request::builder().method("PUT").uri(format!("http://{address}/")).body(axum::body::Body::from_stream(chunks)).unwrap();
    let response = forwarder.serve_http(request).await;
    assert_eq!(response.status(), 200);
    assert_eq!(axum::body::to_bytes(response.into_body(), 1 << 10).await.unwrap(), "in parts");
    server.shutdown().unwrap();
}

#[tokio::test]
async fn the_user_agent_wrapper_names_the_caller_on_a_buffered_answer_too() {
    let (server, address) = serve(app(|request| async move { reply(200, crate::common::header_of(&request, "user-agent").as_str()) })).await;
    let wrapped = x::with_user_agent(Arc::new(Transport::default()), || "node/7".to_string());
    let request = http::Request::builder().uri(format!("http://{address}/")).body(x::empty_body()).unwrap();
    assert_eq!(wrapped.round_trip_stream(request).await.unwrap().into_body(), "node/7");
    server.shutdown().unwrap();
}

#[test]
fn a_name_that_is_no_token_keeps_its_spelling() {
    assert_eq!(hdr::canonical_key("x-amz-meta-city"), "X-Amz-Meta-City");
    assert_eq!(hdr::canonical_key("x-amz meta"), "x-amz meta");
}

#[test]
fn the_client_certificate_resolver_says_what_it_is() {
    let config = TlsConfig { get_client_certificate: Some(Arc::new(|| Err(anyhow::anyhow!("none")))), ..Default::default() };
    let client = x::new_client_config(&config, false).unwrap();
    assert_eq!(format!("{:?}", client.client_auth_cert_resolver), "clientCertResolver");
}
