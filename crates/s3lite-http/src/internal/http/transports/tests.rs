use super::{ConnSettings, RestAdapter, RoundTripper};
use crate::internal::http::dial_linux::DialContext;
use crate::internal::rest::{self, RequestBody, RoundTripper as _};
use bytes::Bytes;
use http_body_util::BodyExt;
use std::io::{Cursor, Read};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[test]
fn default_transport_preserves_an_explicit_dialer_and_tls_options() {
    let dial: DialContext = Arc::new(|_, _, _| Box::pin(async { panic!("configured dialer need not dial") }));
    let settings = ConnSettings {
        dial_context: Some(dial.clone()),
        root_c_as: Some(rustls::RootCertStore::empty()),
        cipher_suites: vec![0xc02f],
        enable_http2: true,
        ..Default::default()
    };
    let transport = settings.get_default_transport(24).clone();
    assert!(Arc::ptr_eq(transport.dial_context.as_ref().unwrap(), &dial));
    assert_eq!(transport.max_idle_conns_per_host, 24);
    assert!(transport.force_attempt_http2 && transport.proxy_from_environment && transport.disable_compression);
    assert_eq!(transport.response_header_timeout, Duration::from_secs(900));
    assert_eq!(transport.idle_conn_timeout, Duration::from_secs(15));
    assert_eq!(transport.read_buffer_size, super::READ_BUFFER_SIZE);
    assert_eq!(transport.write_buffer_size, super::WRITE_BUFFER_SIZE);
    let tls = transport.tls_client_config.unwrap();
    assert!(tls.root_c_as.as_ref().unwrap().is_empty() && !tls.insecure_skip_verify);
    assert_eq!(tls.cipher_suites, [0xc02f]);
    assert_eq!(tls.client_session_cache, super::constants::TLS_CLIENT_SESSION_CACHE_SIZE);
}

#[test]
fn peer_proxy_and_remote_replication_transports_use_their_own_timeouts() {
    let settings = ConnSettings::default();
    let peer = settings.new_internode_http_transport(12);
    assert!(Arc::ptr_eq(&peer(), &peer()));
    let proxy = settings.new_http_transport_with_timeout(Duration::from_secs(7));
    assert!(proxy.dial_context.is_some());
    assert_eq!(proxy.max_idle_conns_per_host, 1024);
    assert_eq!(proxy.response_header_timeout, Duration::from_secs(7));
    assert!(!proxy.force_attempt_http2);
    let target = settings.new_remote_target_http_transport(true);
    assert!(Arc::ptr_eq(&target(), &target()));
    let target = target();
    assert_eq!(target.tls_handshake_timeout, Duration::from_secs(10));
    assert_eq!(target.response_header_timeout, Duration::ZERO);
    assert!(target.tls_client_config.as_ref().unwrap().insecure_skip_verify);
}

#[tokio::test]
async fn a_client_certificate_is_installed_only_when_both_paths_are_specified() {
    let settings = ConnSettings::default();
    let context = CancellationToken::new();
    let cert = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/valid.crt");
    let key = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/valid.key");
    for (cert, key) in [("", key), (cert, "")] {
        let transport = settings.new_http_transport_with_client_certs(context.clone(), cert, key).await.unwrap();
        assert!(transport.tls_client_config.unwrap().get_client_certificate.is_none());
    }
    assert!(settings.new_http_transport_with_client_certs(context.clone(), cert, "missing.key").await.is_err());
    let transport = settings.new_http_transport_with_client_certs(context.clone(), cert, key).await.unwrap();
    assert_eq!(transport.response_header_timeout, Duration::from_secs(60));
    let client_certificate = transport.tls_client_config.unwrap().get_client_certificate.unwrap();
    assert_eq!(client_certificate().unwrap().certificate.len(), 1);
    context.cancel();
}

struct EchoTransport;

#[async_trait::async_trait]
impl RoundTripper for EchoTransport {
    async fn round_trip(&self, request: super::HttpRequest) -> crate::prelude::Result<super::HttpResponse> {
        assert_eq!(request.method(), "POST");
        assert_eq!(request.uri(), "http://node.example:9000/peer?prefix=log");
        assert_eq!(request.headers()["authorization"], "Bearer unit-test");
        Ok(http::Response::builder().status(202).header("x-body-mode", "buffered").body(request.into_body())?)
    }

    async fn round_trip_stream(
        &self,
        request: http::Request<super::ReqBody>,
    ) -> crate::prelude::Result<super::HttpResponse> {
        let (parts, body) = self.round_trip_streaming(request).await?.into_parts();
        Ok(http::Response::from_parts(parts, body.collect().await?.to_bytes()))
    }

    async fn round_trip_streaming(
        &self,
        request: http::Request<super::ReqBody>,
    ) -> crate::prelude::Result<http::Response<super::ReqBody>> {
        assert_eq!(request.method(), "POST");
        assert_eq!(request.headers()["authorization"], "Bearer unit-test");
        Ok(http::Response::builder().status(206).header("x-body-mode", "streamed").body(request.into_body())?)
    }
}

#[tokio::test]
async fn the_rest_adapter_preserves_metadata_for_buffered_and_single_pass_requests() {
    let url = url::Url::parse("http://node.example:9000/peer?prefix=log").unwrap();
    let client = rest::new_client(&url, Arc::new(RestAdapter(Arc::new(EchoTransport))), None);
    let ctx = CancellationToken::new();
    let bodies = [
        (RequestBody::Buffer(Bytes::from_static(b"object")), 202, "buffered"),
        (RequestBody::Reader(Box::new(rest::NopCloser(Cursor::new(b"object")))), 206, "streamed"),
    ];
    for (body, status, mode) in bodies {
        let mut request = client.new_request(&ctx, "POST", url.clone(), Some(body)).unwrap();
        request.header.insert("authorization", http::HeaderValue::from_static("Bearer unit-test"));
        let mut response = RestAdapter(Arc::new(EchoTransport)).round_trip(request).await.unwrap();
        assert_eq!(response.status_code, status);
        assert_eq!(response.header["x-body-mode"], mode);
        let mut value = String::new();
        response.body.read_to_string(&mut value).unwrap();
        assert_eq!(value, "object");
    }
}
