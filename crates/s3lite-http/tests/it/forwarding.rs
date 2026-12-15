//! The forwarder over a transport of the caller, the user agent wrapper, and header values as the handlers read them.
use crate::common::{app, header_of, reply, serve};
use bytes::Bytes;
use s3lite_http::internal::handlers;
use s3lite_http::internal::http::{self as x, hdr, RoundTripper, Transport};
use std::sync::Arc;

fn echo() -> axum::Router {
    app(|request| async move {
        let line = format!("ua={} length={}", header_of(&request, "user-agent"), header_of(&request, "content-length"));
        reply(200, &line)
    })
}

#[tokio::test]
async fn a_forwarder_sends_through_the_transport_it_is_given() {
    let (server, address) = serve(echo()).await;
    let transport: Arc<dyn RoundTripper> = Arc::new(Transport::default());
    let forwarder = handlers::new_forwarder(handlers::Forwarder::default()).with_transport(Arc::new(transport));
    let request = http::Request::builder().method("PUT").uri(format!("http://{address}/object")).body(axum::body::Body::from("four")).unwrap();
    let response = forwarder.serve_http(request).await;
    assert_eq!(response.status(), 200);
    let body = axum::body::to_bytes(response.into_body(), 1 << 10).await.unwrap();
    assert_eq!(body, "ua= length=4");
    server.shutdown().unwrap();
}

#[tokio::test]
async fn the_user_agent_wrapper_names_the_caller_on_both_exchanges() {
    let (server, address) = serve(echo()).await;
    let wrapped = x::with_user_agent(Arc::new(Transport::default()), || "node/7".to_string());
    let request = http::Request::builder().uri(format!("http://{address}/")).body(Bytes::new()).unwrap();
    let buffered = wrapped.round_trip(request).await.unwrap();
    assert!(buffered.body().starts_with(b"ua=node/7 "), "{:?}", buffered.body());
    let request = http::Request::builder().uri(format!("http://{address}/")).body(x::empty_body()).unwrap();
    let streamed = x::collect_response(wrapped.round_trip_streaming(request).await.unwrap()).await.unwrap();
    assert!(streamed.body().starts_with(b"ua=node/7 "), "{:?}", streamed.body());
    server.shutdown().unwrap();
}

#[test]
fn a_header_is_read_whatever_the_case_of_its_name() {
    let mut headers = http::HeaderMap::new();
    headers.insert("x-amz-meta-city", "Lviv".parse().unwrap());
    assert_eq!(hdr::get(&headers, "X-Amz-Meta-City"), "Lviv");
    assert_eq!(hdr::get(&headers, "x-amz-meta-country"), "");
}
