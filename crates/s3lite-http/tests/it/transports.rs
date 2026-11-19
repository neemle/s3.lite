//! `ConnSettings` / `Transport`: defaults of the transports handed to the internode and remote-target clients, real
//! round trips against in-process servers (plain and TLS), compression, response-header timeouts, user agents and
//! the adapters to the REST client.
use s3lite_ctx::Ctx;
use crate::certs_tls::{ok_handler, start_https};
use crate::common::{app, header_of, reply, serve};
use bytes::Bytes;
use s3lite_http::internal::http::{self as x, ConnSettings, RoundTripper, Transport};
use s3lite_http::internal::rest::{self, RestCall};
use std::io::{Read, Write};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn get(address: std::net::SocketAddr, path: &str) -> http::Request<Bytes> {
    http::Request::builder().method("GET").uri(format!("http://{address}{path}")).body(Bytes::new()).unwrap()
}

fn echo() -> axum::Router {
    app(|request| async move {
        match request.uri().path() {
            "/gzip" => {
                let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
                gz.write_all(b"compressed answer").unwrap();
                if header_of(&request, "accept-encoding") == "gzip" {
                    let packed = gz.finish().unwrap();
                    let mut response = reply(200, "");
                    response.headers_mut().insert("content-encoding", "gzip".parse().unwrap());
                    *response.body_mut() = axum::body::Body::from(packed);
                    response
                } else {
                    reply(200, "plain answer")
                }
            }
            "/slow" => {
                tokio::time::sleep(Duration::from_secs(3)).await;
                reply(200, "late")
            }
            _ => reply(200, &format!("ua={}", header_of(&request, "user-agent"))),
        }
    })
}

fn settings() -> ConnSettings {
    ConnSettings { dial_timeout: Duration::from_secs(5), ..Default::default() }
}

#[test]
fn the_default_transport_has_the_internode_tuning() {
    let tr = settings().get_default_transport(0);
    assert_eq!(tr.max_idle_conns_per_host, 1024);
    assert_eq!(tr.idle_conn_timeout, Duration::from_secs(15));
    assert_eq!(tr.response_header_timeout, Duration::from_secs(15 * 60));
    assert_eq!(tr.tls_handshake_timeout, Duration::from_secs(10));
    assert_eq!((tr.write_buffer_size, tr.read_buffer_size), (x::WRITE_BUFFER_SIZE, x::READ_BUFFER_SIZE));
    assert!(tr.disable_compression && !tr.force_attempt_http2 && tr.proxy_from_environment);
    assert!(tr.dial_context.is_some());
}

#[test]
fn explicit_settings_override_the_defaults() {
    let conn_settings = ConnSettings { enable_http2: true, ..settings() };
    let tr = conn_settings.get_default_transport(7);
    assert_eq!(tr.max_idle_conns_per_host, 7);
    assert!(tr.force_attempt_http2);
    assert_eq!(conn_settings.new_http_transport_with_timeout(Duration::from_secs(9)).response_header_timeout, Duration::from_secs(9));
}

#[test]
fn the_proxy_transport_never_uses_http2_and_waits_half_an_hour_for_headers() {
    let conn_settings = ConnSettings { enable_http2: true, ..settings() };
    let tr = conn_settings.new_custom_http_proxy_transport()();
    assert!(!tr.force_attempt_http2);
    assert_eq!(tr.response_header_timeout, Duration::from_secs(30 * 60));
}

#[test]
fn the_remote_target_transport_has_no_header_timeout_and_honours_insecure() {
    let secure = settings().new_remote_target_http_transport(false)();
    assert_eq!(secure.response_header_timeout, Duration::ZERO);
    assert!(!secure.tls_client_config.as_ref().unwrap().insecure_skip_verify);
    let insecure = settings().new_remote_target_http_transport(true)();
    assert!(insecure.tls_client_config.as_ref().unwrap().insecure_skip_verify);
}

#[tokio::test]
async fn a_client_certificate_pair_wires_a_certificate_provider_into_the_transport() {
    let directory = std::env::temp_dir().join(format!("s3lite-http-tr-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let (test_directory, k) = (directory.join("c.crt"), directory.join("c.key"));
    std::fs::write(&test_directory, include_bytes!("../fixtures/go_tls/valid.crt")).unwrap();
    std::fs::write(&k, include_bytes!("../fixtures/go_tls/valid.key")).unwrap();
    let tr = settings().new_http_transport_with_client_certs(CancellationToken::new(), &test_directory.to_string_lossy(), &k.to_string_lossy()).await.unwrap();
    let provider = tr.tls_client_config.as_ref().unwrap().get_client_certificate.clone().expect("a provider");
    assert!(!provider().unwrap().certificate.is_empty());
    assert_eq!(tr.response_header_timeout, Duration::from_secs(60));
    let none = settings().new_http_transport_with_client_certs(CancellationToken::new(), "", "").await.unwrap();
    assert!(none.tls_client_config.as_ref().unwrap().get_client_certificate.is_none());
    let missing = settings().new_http_transport_with_client_certs(CancellationToken::new(), "/no/such.crt", "/no/such.key").await;
    assert!(missing.is_err());
    let _ = std::fs::remove_dir_all(directory);
}

#[tokio::test]
async fn the_internode_transport_round_trips_to_a_plain_server() {
    let (_srv, address) = serve(echo()).await;
    let tr = settings().new_internode_http_transport(0)();
    let response = tr.round_trip(get(address, "/hello")).await.unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.body().as_ref(), b"ua=");
}

#[tokio::test]
async fn the_configured_dial_function_is_used_for_every_connection() {
    let (_srv, address) = serve(echo()).await;
    let dialed = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let log = dialed.clone();
    let real = x::new_internode_dial_context(Duration::from_secs(5), x::TCPOptions::default());
    let dial: x::DialContext = Arc::new(move |ctx, net, dial_address: String| {
        log.lock().push(dial_address.clone());
        real(ctx, net, dial_address)
    });
    let tr = ConnSettings { dial_context: Some(dial), ..settings() }.get_default_transport(0);
    tr.round_trip(get(address, "/")).await.unwrap();
    assert_eq!(*dialed.lock(), vec![address.to_string()]);
}

#[tokio::test]
async fn the_user_agent_wrapper_sets_the_header_on_every_request() {
    let (_srv, address) = serve(echo()).await;
    let tr: Arc<dyn RoundTripper> = Arc::new(settings().get_default_transport(0));
    let tr = x::with_user_agent(tr, || "S3Lite (test)".to_string());
    let response = tr.round_trip(get(address, "/")).await.unwrap();
    assert_eq!(response.body().as_ref(), b"ua=S3Lite (test)");
}

#[tokio::test]
async fn a_slow_server_hits_the_response_header_timeout() {
    let (_srv, address) = serve(echo()).await;
    let tr = settings().new_http_transport_with_timeout(Duration::from_millis(300));
    let test_now = std::time::Instant::now();
    let error = tr.round_trip(get(address, "/slow")).await.unwrap_err();
    assert_eq!(error.to_string(), "net/http: timeout awaiting response headers");
    assert!(test_now.elapsed() < Duration::from_secs(2));
}

#[tokio::test]
async fn gzip_is_requested_and_decoded_transparently_unless_compression_is_disabled() {
    let (_srv, address) = serve(echo()).await;
    let mut tr = settings().get_default_transport(0);
    tr.disable_compression = false;
    let response = tr.round_trip(get(address, "/gzip")).await.unwrap();
    assert_eq!(response.body().as_ref(), b"compressed answer");
    assert!(response.headers().get("content-encoding").is_none(), "the decoded response no longer claims gzip");

    let plain = settings().get_default_transport(0);
    assert_eq!(plain.round_trip(get(address, "/gzip")).await.unwrap().body().as_ref(), b"plain answer");
}

#[tokio::test]
async fn a_refused_connection_is_an_error() {
    let dead = {
        let tcp_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        tcp_listener.local_addr().unwrap()
    };
    assert!(settings().get_default_transport(0).round_trip(get(dead, "/")).await.is_err());
}

#[tokio::test]
async fn insecure_remote_targets_accept_an_untrusted_certificate_and_secure_ones_do_not() {
    let directory = std::env::temp_dir().join(format!("s3lite-http-tr2-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let (test_directory, k) = (directory.join("s.crt"), directory.join("s.key"));
    std::fs::write(&test_directory, include_bytes!("../fixtures/go_tls/valid.crt")).unwrap();
    std::fs::write(&k, include_bytes!("../fixtures/go_tls/valid.key")).unwrap();
    let manager = s3lite_http::pkg::certs::new_manager(&Ctx::background(), &test_directory.to_string_lossy(), &k.to_string_lossy(), s3lite_config::internal::config::load_x509_key_pair).unwrap();
    let address = start_https(&manager, ok_handler("secret")).await;
    let url = format!("https://{address}/");
    let req = || http::Request::builder().uri(url.clone()).body(Bytes::new()).unwrap();

    let secure = settings().new_remote_target_http_transport(false)();
    assert!(secure.round_trip(req()).await.is_err(), "a certificate of an unknown CA must be refused");
    let insecure = settings().new_remote_target_http_transport(true)();
    let response = insecure.round_trip(req()).await.unwrap();
    assert_eq!(response.body().as_ref(), b"secret");
    let _ = std::fs::remove_dir_all(directory);
}

#[tokio::test]
async fn the_rest_adapter_carries_an_rpc_through_a_real_transport() {
    let router = app(|request| async move {
        let (method, path) = (request.method().clone(), request.uri().path().to_string());
        let body = axum::body::to_bytes(request.into_body(), usize::MAX).await.unwrap_or_default();
        reply(200, &format!("{method} {path} body={}", String::from_utf8_lossy(&body)))
    });
    let (_srv, address) = serve(router).await;
    let tr: Arc<dyn RoundTripper> = Arc::new(settings().get_default_transport(0));
    let client = Arc::new(rest::new_client(&url::Url::parse(&format!("http://{address}")).unwrap(), Arc::new(x::RestAdapter(tr)), None));
    let body = rest::RequestBody::Buffer(Bytes::from_static(b"abc"));
    let mut out = client.call(&CancellationToken::new(), RestCall::new("v1/rpc", &Default::default()).with_body(Some(body), -1)).await.unwrap();
    let mut dir = String::new();
    out.read_to_string(&mut dir).unwrap();
    assert_eq!(dir, "POST /v1/rpc body=abc");
}

#[tokio::test]
async fn the_streaming_round_trip_hands_over_the_response_body_as_a_stream() {
    use tokio::io::AsyncReadExt;
    let (_srv, address) = serve(echo()).await;
    let tr: Arc<dyn RoundTripper> = Arc::new(settings().get_default_transport(0));
    let (parts, _) = get(address, "/").into_parts();
    let response = tr.round_trip_streaming(http::Request::from_parts(parts, x::empty_body())).await.unwrap();
    assert_eq!(response.status(), 200);
    let mut text = String::new();
    x::body_reader(response.into_body()).read_to_string(&mut text).await.unwrap();
    assert!(text.starts_with("ua="), "{text}");
}

#[test]
fn a_copied_transport_starts_with_its_own_connection_pool_but_keeps_the_settings() {
    let mut tr = settings().get_default_transport(3);
    tr.response_header_timeout = Duration::from_secs(1);
    let copy: Transport = tr.clone();
    assert_eq!(copy.response_header_timeout, Duration::from_secs(1));
    assert_eq!(copy.max_idle_conns_per_host, 3);
}
