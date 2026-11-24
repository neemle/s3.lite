//! Small paths of the HTTP plumbing the larger tests pass by: header values HTTP cannot carry, names that do not resolve
//! for a dial or a listen, bodies of unknown length and a body that fails on its way to the peer.
use crate::it_tests::common::{app, reply, serve};
use bytes::Bytes;
use http_body_util::{BodyExt, StreamBody};
use hyper::body::Frame;
use crate::internal::http::{self as x, hdr, RoundTripper, Transport};
use s3lite_kernel::domain::kernel::roundtrip::ReqBody;
use tokio_util::sync::CancellationToken;

#[test]
fn a_header_name_or_value_http_cannot_carry_is_left_out() {
    let mut headers = http::HeaderMap::new();
    hdr::set(&mut headers, "bad name", "v");
    hdr::set(&mut headers, "x-ok", "bad\nvalue");
    hdr::add(&mut headers, "bad name", "v");
    hdr::add(&mut headers, "x-ok", "bad\nvalue");
    assert!(headers.is_empty());
    hdr::add(&mut headers, "x-ok", "v1");
    hdr::add(&mut headers, "x-ok", "v2");
    assert_eq!(hdr::values(&headers, "x-ok"), vec!["v1", "v2"]);
}

#[tokio::test]
async fn a_name_that_does_not_resolve_fails_the_dial_and_the_listen() {
    let dialer = x::NetDialer { timeout: std::time::Duration::from_secs(10), ..Default::default() };
    assert!(dialer.dial_context(CancellationToken::new(), "tcp", "no-such-host.invalid:80").await.is_err());
    let dial = x::dial_context_with_lookup_host(None, None);
    assert!(dial(CancellationToken::new(), "tcp".into(), "no-such-host.invalid:80".into()).await.is_err());
    let addresses = ["no-such-host.invalid:1".to_string(), "192.0.2.1:1".to_string()];
    let (listener, errors) = x::new_http_listener(CancellationToken::new(), &addresses, x::TCPOptions::default()).await;
    assert!(listener.is_none());
    assert!(errors.iter().all(Option::is_some), "an unresolvable name and an address of no interface are both listen errors");
}

fn stream(items: Vec<std::io::Result<Frame<Bytes>>>) -> ReqBody {
    StreamBody::new(futures::stream::iter(items)).boxed_unsync()
}

#[tokio::test]
async fn a_body_of_unknown_length_is_sent_to_the_end_and_a_failing_one_fails_the_request() {
    let (_server, address) = serve(app(|request| async move {
        let body = axum::body::to_bytes(request.into_body(), 1 << 20).await.unwrap_or_default();
        reply(200, &format!("got {}", body.len()))
    }))
    .await;
    let transport = Transport::default();
    let uri = format!("http://{address}/up");
    let two_frames = stream(vec![Ok(Frame::data(Bytes::from("ab"))), Ok(Frame::data(Bytes::from("cde")))]);
    let answer = transport.round_trip_streaming(http::Request::post(&uri).body(two_frames).unwrap()).await.unwrap();
    assert_eq!(answer.into_body().collect().await.unwrap().to_bytes(), "got 5");
    let failing = stream(vec![Ok(Frame::data(Bytes::from("ab"))), Err(std::io::Error::other("source failed"))]);
    assert!(transport.round_trip_streaming(http::Request::post(&uri).body(failing).unwrap()).await.is_err());
}

#[tokio::test]
async fn a_client_certificate_without_its_key_adds_no_certificate_provider() {
    let settings = x::ConnSettings { dial_timeout: std::time::Duration::from_secs(5), ..Default::default() };
    let transport = settings.new_http_transport_with_client_certs(CancellationToken::new(), "/some/cert.crt", "").await.unwrap();
    assert!(transport.tls_client_config.as_ref().unwrap().get_client_certificate.is_none());
}
