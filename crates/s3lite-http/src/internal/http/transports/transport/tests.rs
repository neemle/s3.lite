use super::Transport;
use crate::internal::http::dial_dnscache::dial_context_with_lookup_host;
use crate::internal::http::tlsconf::{new_client_config, TlsConfig};
use crate::internal::http::transports::pool_inner::PoolInner;
use crate::internal::http::transports::transport_conn_settings::TransportConnSettings;
use crate::internal::http::transports::TransportConnector;
use bytes::Bytes;
use http_body_util::{BodyExt, Empty};
use hyper_util::client::proxy::matcher::Matcher;
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper};
use std::io::Write;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// A one-connection HTTP server: answers with `answer` once the request head is in and hands the head back.
async fn fake_server(answer: Vec<u8>) -> (std::net::SocketAddr, tokio::task::JoinHandle<String>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let (mut tcp, _) = listener.accept().await.unwrap();
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            tcp.read_exact(&mut byte).await.unwrap();
            head.push(byte[0]);
        }
        tcp.write_all(&answer).await.unwrap();
        String::from_utf8(head).unwrap()
    });
    (address, task)
}

fn empty() -> ReqBody {
    Empty::<Bytes>::new().map_err(|never| match never {}).boxed_unsync()
}

fn answer(text: &str) -> Vec<u8> {
    text.as_bytes().to_vec()
}

#[tokio::test]
async fn a_transport_with_default_settings_round_trips_and_a_cut_body_is_an_error() {
    let transport = Transport::default();
    let (address, server) = fake_server(answer("HTTP/1.1 200 OK\r\ncontent-length: 3\r\n\r\nhey")).await;
    let request = http::Request::get(format!("http://{address}/x")).body(empty()).unwrap();
    let response = transport.round_trip_stream(request).await.unwrap();
    assert_eq!(response.body(), "hey");
    assert!(server.await.unwrap().to_ascii_lowercase().contains("accept-encoding: gzip"));
    let (address, server) = fake_server(answer("HTTP/1.1 200 OK\r\ncontent-length: 100\r\n\r\nshort")).await;
    let request = http::Request::get(format!("http://{address}/x")).body(empty()).unwrap();
    let error = transport.round_trip_stream(request).await.err().unwrap();
    assert_eq!(error.to_string(), "net/http: read response body");
    server.await.unwrap();
}

fn gzip(text: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(text).unwrap();
    let packed = encoder.finish().unwrap();
    let mut reply = format!("HTTP/1.1 200 OK\r\ncontent-encoding: gzip\r\ncontent-length: {}\r\n\r\n", packed.len()).into_bytes();
    reply.extend_from_slice(&packed);
    reply
}

#[tokio::test]
async fn a_gzip_body_is_decoded_only_when_the_transport_asked_for_it() {
    let transport = Transport::default();
    let (address, server) = fake_server(gzip(b"unpacked")).await;
    let response = transport.round_trip_stream(http::Request::get(format!("http://{address}/")).body(empty()).unwrap()).await.unwrap();
    assert_eq!((response.body().as_ref(), response.headers().contains_key("content-encoding")), (&b"unpacked"[..], false));
    server.await.unwrap();
    // a caller that sets its own Accept-Encoding or Range gets the bytes the peer sent, and so does a HEAD request
    for build in [
        http::Request::get("http://placeholder/").header("accept-encoding", "identity"),
        http::Request::get("http://placeholder/").header("range", "bytes=0-1"),
        http::Request::head("http://placeholder/"),
    ] {
        let (address, server) = fake_server(gzip(b"unpacked")).await;
        let request = build.uri(format!("http://{address}/")).body(empty()).unwrap();
        let response = transport.round_trip_stream(request).await.unwrap();
        assert!(response.headers().contains_key("content-encoding"));
        server.await.unwrap();
    }
    let plain = Transport { disable_compression: true, ..Default::default() };
    let (address, server) = fake_server(gzip(b"unpacked")).await;
    let response = plain.round_trip_stream(http::Request::get(format!("http://{address}/")).body(empty()).unwrap()).await.unwrap();
    assert!(response.headers().contains_key("content-encoding"));
    assert!(!server.await.unwrap().to_ascii_lowercase().contains("accept-encoding"));
}

#[tokio::test]
async fn a_server_that_does_not_answer_hits_the_header_timeout_counted_from_the_end_of_the_request() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let silent = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        tokio::time::sleep(Duration::from_secs(30)).await;
        drop(tcp);
    });
    let transport = Transport { response_header_timeout: Duration::from_millis(100), ..Default::default() };
    let request = http::Request::get(format!("http://{address}/")).body(empty()).unwrap();
    let error = transport.round_trip_streaming(request).await.err().unwrap();
    assert_eq!(error.to_string(), "net/http: timeout awaiting response headers");
    silent.abort();
}

#[tokio::test]
async fn a_send_without_a_body_signal_still_honours_the_header_timeout_and_every_tuning_builds_a_pool() {
    let transport = Transport {
        response_header_timeout: Duration::from_secs(30),
        max_idle_conns_per_host: 5,
        idle_conn_timeout: Duration::from_secs(30),
        read_buffer_size: 16 << 10,
        proxy_from_environment: true,
        ..Default::default()
    };
    let (address, server) = fake_server(answer("HTTP/1.1 204 No Content\r\n\r\n")).await;
    let request = hyper::Request::get(format!("http://{address}/")).body(empty()).unwrap();
    assert_eq!(transport.send(request, None).await.unwrap().status(), 204);
    server.await.unwrap();
}

/// A transport whose pool goes through a forward proxy at `proxy` (a URL with or without credentials).
fn proxied(proxy: &str) -> Transport {
    let matcher = Arc::new(Matcher::builder().all(proxy.to_string()).build());
    let settings = TransportConnSettings {
        dial: dial_context_with_lookup_host(None, None),
        tls: Arc::new(new_client_config(&TlsConfig::default(), false).unwrap()),
        tls_handshake_timeout: Duration::ZERO,
        proxy: Some(matcher.clone()),
    };
    let client = hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new()).build(TransportConnector(Arc::new(settings)));
    let transport = Transport::default();
    *transport.pool.0.lock().unwrap() = Some(Arc::new(PoolInner { client, proxy: Some(matcher) }));
    transport
}

#[tokio::test]
async fn plain_http_through_a_forward_proxy_carries_the_proxy_credentials_in_the_request() {
    let (proxy, server) = fake_server(answer("HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n")).await;
    let transport = proxied(&format!("http://user:secret@{proxy}"));
    let request = http::Request::get("http://example.test/obj").body(empty()).unwrap();
    assert_eq!(transport.round_trip_streaming(request).await.unwrap().status(), 200);
    let head = server.await.unwrap();
    assert!(head.starts_with("GET http://example.test/obj HTTP/1.1\r\n"), "{head}");
    assert!(head.to_ascii_lowercase().contains("proxy-authorization: basic dxnlcjpzzwnyzxq="), "{head}");
}

#[tokio::test]
async fn a_proxy_without_credentials_loopback_targets_and_https_targets_get_no_proxy_header() {
    let (proxy, server) = fake_server(answer("HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n")).await;
    let transport = proxied(&format!("http://{proxy}"));
    let request = http::Request::get("http://example.test/obj").body(empty()).unwrap();
    assert_eq!(transport.round_trip_streaming(request).await.unwrap().status(), 200);
    assert!(!server.await.unwrap().to_ascii_lowercase().contains("proxy-authorization"));
    // a loopback target is not sent through the proxy at all
    let (target, server) = fake_server(answer("HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n")).await;
    let transport = proxied("http://user:secret@127.0.0.1:9");
    let request = http::Request::get(format!("http://{target}/obj")).body(empty()).unwrap();
    assert_eq!(transport.round_trip_streaming(request).await.unwrap().status(), 200);
    assert!(!server.await.unwrap().to_ascii_lowercase().contains("proxy-authorization"));
    // an https target is tunnelled, the credentials do not travel in the request itself: the tunnel to a dead proxy fails
    let transport = proxied("http://user:secret@127.0.0.1:9");
    let request = http::Request::get("https://example.test/obj").body(empty()).unwrap();
    assert!(transport.round_trip_streaming(request).await.is_err());
}

#[tokio::test]
async fn a_failed_dial_is_reported_before_the_response_header_deadline() {
    let kind = std::io::ErrorKind::AddrNotAvailable;
    let transport = Transport {
        response_header_timeout: Duration::from_secs(30),
        dial_context: Some(Arc::new(move |_, _, _| Box::pin(async move { Err(std::io::Error::from(kind).into()) }))),
        ..Default::default()
    };
    let request = http::Request::get("http://node1.example:9000/item").body(empty()).unwrap();
    let error = transport.round_trip_streaming(request).await.err().unwrap();
    assert_eq!(error.downcast_ref::<std::io::Error>().map(std::io::Error::kind), Some(kind), "{error}");
    assert!(error.to_string().contains("node1.example:9000"));
    assert!(crate::pkg::net::is_network_or_host_down(&error, false));
}

#[tokio::test]
async fn a_non_io_dial_error_preserves_the_remote_address_and_the_reason() {
    let transport = Transport {
        dial_context: Some(Arc::new(|_, _, _| Box::pin(async { Err(anyhow::anyhow!("no addresses to dial")) }))),
        ..Default::default()
    };
    let request = http::Request::get("http://node1.example:9000/item").body(empty()).unwrap();
    let error = transport.round_trip_streaming(request).await.err().unwrap();
    assert_eq!(error.to_string(), "Get \"http://node1.example:9000/item\": no addresses to dial");
}
