use super::{Forwarder, new_forwarder};
use crate::internal::http::ConnSettings;
use axum::body::Body;
use bytes::Bytes;
use futures::StreamExt as _;
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper};
use std::sync::Arc;

struct Echo;

#[async_trait::async_trait]
impl RoundTripper for Echo {
    async fn round_trip_streaming(&self, request: http::Request<ReqBody>) -> anyhow::Result<http::Response<ReqBody>> {
        Ok(http::Response::new(request.into_body()))
    }
}

fn forwarding_over(transport: Arc<dyn RoundTripper>) -> Forwarder {
    new_forwarder(Forwarder::default()).with_transport(Arc::new(transport))
}

#[tokio::test]
async fn a_shared_round_tripper_carries_the_forwarded_request() {
    let forwarder = forwarding_over(Arc::new(Echo));
    let request = http::Request::get("http://node.test/key").body(Bytes::from_static(b"payload")).unwrap();

    let response = forwarder.serve_http(request).await;

    assert_eq!(axum::body::to_bytes(response.into_body(), 64).await.unwrap(), "payload");
}

#[tokio::test]
async fn a_shared_round_tripper_relays_a_body_before_it_ends() {
    let forwarder = forwarding_over(Arc::new(Echo));
    let first = futures::stream::iter([Ok::<_, std::io::Error>(Bytes::from_static(b"first"))]);
    let unfinished = Body::from_stream(first.chain(futures::stream::pending()));
    let request = http::Request::put("http://node.test/key").body(unfinished).unwrap();

    let response = forwarder.serve_http(request).await;

    assert_eq!(response.into_body().into_data_stream().next().await.unwrap().unwrap(), "first");
}

async fn receive_upload(listener: tokio::net::TcpListener) -> String {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let (mut socket, _) = listener.accept().await.unwrap();
    let mut received = Vec::new();
    while !received.ends_with(b"payload") {
        assert_ne!(socket.read_buf(&mut received).await.unwrap(), 0);
    }
    socket.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n").await.unwrap();
    String::from_utf8(received).unwrap()
}

#[tokio::test]
async fn the_remote_target_transport_sends_the_body_with_its_length_to_the_peer() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let uri = format!("http://{}/bucket/object", listener.local_addr().unwrap());
    let peer = tokio::spawn(receive_upload(listener));
    let forwarder = forwarding_over(ConnSettings::default().new_remote_target_http_transport(false)());
    let request = http::Request::put(uri).body(Bytes::from_static(b"payload")).unwrap();

    let response = forwarder.serve_http(request).await;

    assert_eq!(response.status(), http::StatusCode::OK);
    assert!(peer.await.unwrap().contains("content-length: 7"));
}
