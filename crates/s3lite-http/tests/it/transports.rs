//! `ConnSettings` / `Transport`: defaults of the transports handed to the internode and remote-target clients, real
//! round trips against in-process servers (plain and TLS), compression, response-header timeouts, user agents and
//! the adapters to the REST client.
use crate::certs_tls::{ok_handler, start_https};
use crate::common::{reply, serve};
use bytes::Bytes;
use s3lite_gostd::vendor::net_http as nh;
use s3lite_http::internal::http::{self as x, ConnSettings, RoundTripper, Transport};
use s3lite_http::internal::rest;
use std::io::{Read, Write};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn get(addr: std::net::SocketAddr, path: &str) -> http::Request<Bytes> {
    http::Request::builder().method("GET").uri(format!("http://{addr}{path}")).body(Bytes::new()).unwrap()
}

fn echo() -> nh::Handler {
    nh::HandlerFunc::new(|mut w: nh::ResponseWriterHandle, r: nh::Request| async move {
        match r.URL.Path.as_str() {
            "/gzip" => {
                let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
                gz.write_all(b"compressed answer").unwrap();
                if r.Header.Get("Accept-Encoding") == "gzip" {
                    w.Header().Set("Content-Encoding", "gzip");
                    let packed = gz.finish().unwrap();
                    w.WriteHeader(200);
                    let _ = w.Write(&packed);
                } else {
                    reply(&mut w, 200, "plain answer");
                }
            }
            "/slow" => {
                tokio::time::sleep(Duration::from_secs(3)).await;
                reply(&mut w, 200, "late");
            }
            _ => reply(&mut w, 200, &format!("ua={}", r.Header.Get("User-Agent"))),
        }
    })
}

fn settings() -> ConnSettings {
    ConnSettings { DialTimeout: Duration::from_secs(5), ..Default::default() }
}

#[test]
fn the_default_transport_has_the_internode_tuning() {
    let tr = settings().getDefaultTransport(0);
    assert_eq!(tr.MaxIdleConnsPerHost, 1024);
    assert_eq!(tr.IdleConnTimeout, Duration::from_secs(15));
    assert_eq!(tr.ResponseHeaderTimeout, Duration::from_secs(15 * 60));
    assert_eq!(tr.TLSHandshakeTimeout, Duration::from_secs(10));
    assert_eq!((tr.WriteBufferSize, tr.ReadBufferSize), (x::WriteBufferSize, x::ReadBufferSize));
    assert!(tr.DisableCompression && !tr.ForceAttemptHTTP2 && tr.ProxyFromEnvironment);
    assert!(tr.DialContext.is_some());
}

#[test]
fn explicit_settings_override_the_defaults() {
    let s = ConnSettings { EnableHTTP2: true, ..settings() };
    let tr = s.getDefaultTransport(7);
    assert_eq!(tr.MaxIdleConnsPerHost, 7);
    assert!(tr.ForceAttemptHTTP2);
    assert_eq!(s.NewHTTPTransportWithTimeout(Duration::from_secs(9)).ResponseHeaderTimeout, Duration::from_secs(9));
}

#[test]
fn the_proxy_transport_never_uses_http2_and_waits_half_an_hour_for_headers() {
    let s = ConnSettings { EnableHTTP2: true, ..settings() };
    let tr = s.NewCustomHTTPProxyTransport()();
    assert!(!tr.ForceAttemptHTTP2);
    assert_eq!(tr.ResponseHeaderTimeout, Duration::from_secs(30 * 60));
}

#[test]
fn the_remote_target_transport_has_no_header_timeout_and_honours_insecure() {
    let secure = settings().NewRemoteTargetHTTPTransport(false)();
    assert_eq!(secure.ResponseHeaderTimeout, Duration::ZERO);
    assert!(!secure.TLSClientConfig.as_ref().unwrap().InsecureSkipVerify);
    let insecure = settings().NewRemoteTargetHTTPTransport(true)();
    assert!(insecure.TLSClientConfig.as_ref().unwrap().InsecureSkipVerify);
}

#[tokio::test]
async fn a_client_certificate_pair_wires_a_certificate_provider_into_the_transport() {
    let dir = std::env::temp_dir().join(format!("s3lite-http-tr-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (c, k) = (dir.join("c.crt"), dir.join("c.key"));
    std::fs::write(&c, include_bytes!("../fixtures/go_tls/valid.crt")).unwrap();
    std::fs::write(&k, include_bytes!("../fixtures/go_tls/valid.key")).unwrap();
    let tr = settings().NewHTTPTransportWithClientCerts(CancellationToken::new(), &c.to_string_lossy(), &k.to_string_lossy()).await.unwrap();
    let provider = tr.TLSClientConfig.as_ref().unwrap().GetClientCertificate.clone().expect("a provider");
    assert!(!provider().unwrap().Certificate.is_empty());
    assert_eq!(tr.ResponseHeaderTimeout, Duration::from_secs(60));
    let none = settings().NewHTTPTransportWithClientCerts(CancellationToken::new(), "", "").await.unwrap();
    assert!(none.TLSClientConfig.as_ref().unwrap().GetClientCertificate.is_none());
    let missing = settings().NewHTTPTransportWithClientCerts(CancellationToken::new(), "/no/such.crt", "/no/such.key").await;
    assert!(missing.is_err());
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn the_internode_transport_round_trips_to_a_plain_server() {
    let (_srv, addr) = serve(echo()).await;
    let tr = settings().NewInternodeHTTPTransport(0)();
    let resp = tr.RoundTrip(get(addr, "/hello")).await.unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.body().as_ref(), b"ua=");
}

#[tokio::test]
async fn the_configured_dial_function_is_used_for_every_connection() {
    let (_srv, addr) = serve(echo()).await;
    let dialed = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let log = dialed.clone();
    let real = x::NewInternodeDialContext(Duration::from_secs(5), x::TCPOptions::default());
    let dial: x::DialContext = Arc::new(move |ctx, net, a: String| {
        log.lock().push(a.clone());
        real(ctx, net, a)
    });
    let tr = ConnSettings { DialContext: Some(dial), ..settings() }.getDefaultTransport(0);
    tr.RoundTrip(get(addr, "/")).await.unwrap();
    assert_eq!(*dialed.lock(), vec![addr.to_string()]);
}

#[tokio::test]
async fn the_user_agent_wrapper_sets_the_header_on_every_request() {
    let (_srv, addr) = serve(echo()).await;
    let tr: Arc<dyn RoundTripper> = Arc::new(settings().getDefaultTransport(0));
    let tr = x::WithUserAgent(tr, || "S3Lite (test)".to_string());
    let resp = tr.RoundTrip(get(addr, "/")).await.unwrap();
    assert_eq!(resp.body().as_ref(), b"ua=S3Lite (test)");
}

#[tokio::test]
async fn a_slow_server_hits_the_response_header_timeout() {
    let (_srv, addr) = serve(echo()).await;
    let tr = settings().NewHTTPTransportWithTimeout(Duration::from_millis(300));
    let t = std::time::Instant::now();
    let e = tr.RoundTrip(get(addr, "/slow")).await.unwrap_err();
    assert_eq!(e.to_string(), "net/http: timeout awaiting response headers");
    assert!(t.elapsed() < Duration::from_secs(2));
}

#[tokio::test]
async fn gzip_is_requested_and_decoded_transparently_unless_compression_is_disabled() {
    let (_srv, addr) = serve(echo()).await;
    let mut tr = settings().getDefaultTransport(0);
    tr.DisableCompression = false;
    let resp = tr.RoundTrip(get(addr, "/gzip")).await.unwrap();
    assert_eq!(resp.body().as_ref(), b"compressed answer");
    assert!(resp.headers().get("content-encoding").is_none(), "the decoded response no longer claims gzip");

    let plain = settings().getDefaultTransport(0);
    assert_eq!(plain.RoundTrip(get(addr, "/gzip")).await.unwrap().body().as_ref(), b"plain answer");
}

#[tokio::test]
async fn a_refused_connection_is_an_error() {
    let dead = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    };
    assert!(settings().getDefaultTransport(0).RoundTrip(get(dead, "/")).await.is_err());
}

#[tokio::test]
async fn insecure_remote_targets_accept_an_untrusted_certificate_and_secure_ones_do_not() {
    let dir = std::env::temp_dir().join(format!("s3lite-http-tr2-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (c, k) = (dir.join("s.crt"), dir.join("s.key"));
    std::fs::write(&c, include_bytes!("../fixtures/go_tls/valid.crt")).unwrap();
    std::fs::write(&k, include_bytes!("../fixtures/go_tls/valid.key")).unwrap();
    let m = s3lite_http::pkg::certs::NewManager(&s3lite_gostd::vendor::context::Background(), &c.to_string_lossy(), &k.to_string_lossy(), s3lite_config::internal::config::LoadX509KeyPair).unwrap();
    let addr = start_https(&m, ok_handler("secret")).await;
    let url = format!("https://{addr}/");
    let req = || http::Request::builder().uri(url.clone()).body(Bytes::new()).unwrap();

    let secure = settings().NewRemoteTargetHTTPTransport(false)();
    assert!(secure.RoundTrip(req()).await.is_err(), "a certificate of an unknown CA must be refused");
    let insecure = settings().NewRemoteTargetHTTPTransport(true)();
    let resp = insecure.RoundTrip(req()).await.unwrap();
    assert_eq!(resp.body().as_ref(), b"secret");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn the_rest_adapter_carries_an_rpc_through_a_real_transport() {
    let h = nh::HandlerFunc::new(|mut w: nh::ResponseWriterHandle, r: nh::Request| async move {
        let mut body = Vec::new();
        let mut b = r.Body.clone();
        let _ = tokio::io::AsyncReadExt::read_to_end(&mut b, &mut body).await;
        reply(&mut w, 200, &format!("{} {} body={}", r.Method, r.URL.Path, String::from_utf8_lossy(&body)));
    });
    let (_srv, addr) = serve(h).await;
    let tr: Arc<dyn RoundTripper> = Arc::new(settings().getDefaultTransport(0));
    let client = Arc::new(rest::NewClient(&url::Url::parse(&format!("http://{addr}")).unwrap(), Arc::new(x::restAdapter(tr)), None));
    let body = rest::RequestBody::Buffer(Bytes::from_static(b"abc"));
    let mut out = client.Call(&CancellationToken::new(), "v1/rpc", &Default::default(), Some(body), -1).await.unwrap();
    let mut s = String::new();
    out.read_to_string(&mut s).unwrap();
    assert_eq!(s, "POST /v1/rpc body=abc");
}

#[tokio::test]
async fn the_net_http_adapter_serves_a_vendor_request() {
    use s3lite_http::internal::http::IntoNetRoundTripper;
    use s3lite_gostd::vendor::net_http::RoundTripper as _;
    let (_srv, addr) = serve(echo()).await;
    let tr: Arc<dyn RoundTripper> = Arc::new(settings().getDefaultTransport(0));
    let net = tr.into_round_tripper();
    let req = nh::NewRequest("GET", &format!("http://{addr}/"), Vec::<u8>::new()).unwrap();
    let resp = net.RoundTrip(req).await.unwrap();
    assert_eq!(resp.StatusCode, 200);
    assert!(resp.Status.starts_with("200"));
}

#[test]
fn a_copied_transport_starts_with_its_own_connection_pool_but_keeps_the_settings() {
    let mut tr = settings().getDefaultTransport(3);
    tr.ResponseHeaderTimeout = Duration::from_secs(1);
    let copy: Transport = tr.clone();
    assert_eq!(copy.ResponseHeaderTimeout, Duration::from_secs(1));
    assert_eq!(copy.MaxIdleConnsPerHost, 3);
}
