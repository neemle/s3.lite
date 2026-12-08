use super::TransportConnSettings;
use crate::internal::http::dial_dnscache::dial_context_with_lookup_host;
use crate::internal::http::tlsconf::{new_client_config, TlsConfig};
use hyper_util::client::proxy::matcher::Matcher;
use rustls::pki_types::{pem::PemObject as _, CertificateDer, PrivateKeyDer};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const CA1: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/ca1.pem"));
const VALID_CRT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/valid.crt"));
const VALID_KEY: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/valid.key"));

fn settings(proxy: Option<String>, handshake_timeout: Duration) -> TransportConnSettings {
    let mut roots = rustls::RootCertStore::empty();
    for certificate in CertificateDer::pem_slice_iter(CA1) {
        roots.add(certificate.unwrap()).unwrap();
    }
    TransportConnSettings {
        dial: dial_context_with_lookup_host(None, None),
        tls: Arc::new(new_client_config(&TlsConfig { root_c_as: Some(roots), ..Default::default() }, false).unwrap()),
        tls_handshake_timeout: handshake_timeout,
        proxy: proxy.map(|url| Arc::new(Matcher::builder().all(url).build())),
    }
}

async fn listener() -> (tokio::net::TcpListener, std::net::SocketAddr) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    (listener, address)
}

#[tokio::test]
async fn a_uri_without_a_supported_scheme_is_refused() {
    let tcp = settings(None, Duration::ZERO);
    let ftp = tcp.connect("ftp://example.test/".parse().unwrap()).await.err().unwrap();
    assert_eq!(ftp.to_string(), "net/http: unsupported protocol scheme \"ftp\"");
    let relative = tcp.connect(http::Uri::from_static("/relative")).await.err().unwrap();
    assert_eq!(relative.to_string(), "net/http: unsupported protocol scheme \"\"");
}

#[tokio::test]
async fn dial_context_receives_the_direct_target_or_proxy_address() {
    let attempts = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut direct = settings(None, Duration::ZERO);
    let seen = attempts.clone();
    direct.dial = Arc::new(move |_ctx, network, address| {
        seen.lock().unwrap().push((network, address));
        Box::pin(async { Err(std::io::Error::from(std::io::ErrorKind::ConnectionRefused).into()) })
    });
    let error = match direct.connect("http://example.test:8080/object".parse().unwrap()).await {
        Err(error) => error,
        Ok(_) => panic!("the injected dial failure should be returned"),
    };
    assert_eq!(error.to_string(), "dial tcp example.test:8080: connect: connection refused");

    let mut proxied = settings(Some("http://proxy.example:3128".to_string()), Duration::ZERO);
    let seen = attempts.clone();
    proxied.dial = Arc::new(move |_ctx, network, address| {
        seen.lock().unwrap().push((network, address));
        Box::pin(async { Err(std::io::Error::from(std::io::ErrorKind::TimedOut).into()) })
    });
    let error = match proxied.connect("http://example.test/object".parse().unwrap()).await {
        Err(error) => error,
        Ok(_) => panic!("the injected proxy dial failure should be returned"),
    };
    assert!(error.to_string().contains("timed out"), "{error}");
    assert_eq!(
        *attempts.lock().unwrap(),
        [("tcp".to_string(), "example.test:8080".to_string()), ("tcp".to_string(), "proxy.example:3128".to_string())]
    );
}

fn one_memory_connection(
    mut settings: TransportConnSettings,
    address: &'static str,
) -> (TransportConnSettings, tokio::io::DuplexStream) {
    let (local, peer) = tokio::io::duplex(1024);
    let local = std::sync::Mutex::new(Some(local));
    settings.dial = Arc::new(move |ctx, network, target| {
        assert_eq!((network.as_str(), target.as_str()), ("tcp", address));
        assert!(!ctx.is_cancelled());
        let stream = local.lock().unwrap().take().expect("only one connection");
        Box::pin(async move { Ok(Box::new(stream) as crate::internal::http::dial_dnscache::Conn) })
    });
    (settings, peer)
}

async fn read_request_head(peer: &mut tokio::io::DuplexStream) -> String {
    let mut head = Vec::new();
    for _ in 0..512 {
        head.push(peer.read_u8().await.unwrap());
        if head.ends_with(b"\r\n\r\n") {
            return String::from_utf8(head).unwrap();
        }
    }
    panic!("request head exceeds the fixture capacity");
}

#[tokio::test]
async fn memory_http_proxy_route_emits_an_absolute_form_request() {
    use crate::internal::http::transports::{empty_body, TransportConnector};
    use http_body_util::BodyExt;

    let (settings, mut peer) = one_memory_connection(
        settings(Some("http://proxy.example".to_string()), Duration::ZERO),
        "proxy.example:80",
    );
    let client = hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new())
        .pool_max_idle_per_host(0)
        .build(TransportConnector(Arc::new(settings)));
    let request = http::Request::get("http://example.test:8080/catalog?q=monthly").body(empty_body()).unwrap();

    let (response, head) = tokio::join!(
        async move {
            let response = client.request(request).await.unwrap();
            let (parts, body) = response.into_parts();
            (parts, body.collect().await.unwrap().to_bytes())
        },
        async {
            let head = read_request_head(&mut peer).await;
            peer.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nlist").await.unwrap();
            head
        },
    );
    let (parts, body) = response;
    assert_eq!(parts.status, http::StatusCode::OK);
    assert_eq!(body.as_ref(), b"list");
    let mut lines = head.lines();
    assert_eq!(lines.next(), Some("GET http://example.test:8080/catalog?q=monthly HTTP/1.1"));
    assert!(lines.any(|line| line.eq_ignore_ascii_case("host: example.test:8080")), "{head}");
}

#[tokio::test]
async fn memory_plain_routes_return_the_stream_and_bypass_the_proxy_for_loopback() {
    use hyper_util::client::legacy::connect::Connection;

    for (uri, proxy, target) in [
        ("http://catalog.example/report", None, "catalog.example:80"),
        ("http://[::1]:8080/report", Some("http://proxy.example:3128".to_string()), "[::1]:8080"),
    ] {
        let (settings, mut peer) = one_memory_connection(settings(proxy, Duration::ZERO), target);
        let connection = settings.connect(http::Uri::from_static(uri)).await.unwrap();
        let metadata = connection.connected();
        assert!(!metadata.is_proxied() && !metadata.is_negotiated_h2());

        let mut io = hyper_util::rt::TokioIo::new(connection);
        io.write_all(b"request").await.unwrap();
        io.flush().await.unwrap();
        let mut sent = [0; 7];
        peer.read_exact(&mut sent).await.unwrap();
        assert_eq!(&sent, b"request");
        peer.write_all(b"reply").await.unwrap();
        let mut received = [0; 5];
        io.read_exact(&mut received).await.unwrap();
        assert_eq!(&received, b"reply");
    }
}

#[tokio::test]
async fn memory_https_proxy_refusal_names_the_connect_target_and_status() {
    let (settings, mut peer) = one_memory_connection(
        settings(Some("http://user:secret@proxy.example:3128".to_string()), Duration::ZERO),
        "proxy.example:3128",
    );
    let (connection, head) = tokio::join!(
        async move { settings.connect(http::Uri::from_static("https://example.test/catalog")).await },
        async {
            let head = read_request_head(&mut peer).await;
            peer.write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\n\r\n").await.unwrap();
            head
        },
    );
    assert_eq!(
        head,
        "CONNECT example.test:443 HTTP/1.1\r\nHost: example.test:443\r\nProxy-Authorization: Basic dXNlcjpzZWNyZXQ=\r\n\r\n",
    );
    let error = connection.err().expect("proxy refusal must prevent opening a TLS connection");
    assert_eq!(error.to_string(), "net/http: proxy CONNECT to example.test:443 failed: HTTP/1.1 407 Proxy Authentication Required");
}

#[tokio::test]
async fn memory_connect_truncated_reply_stops_before_tls() {
    let (settings, mut peer) = one_memory_connection(
        settings(Some("http://proxy.example:3128".to_string()), Duration::ZERO),
        "proxy.example:3128",
    );
    let (connection, head) = tokio::join!(
        async move { settings.connect(http::Uri::from_static("https://example.test:8443/")).await },
        async {
            let head = read_request_head(&mut peer).await;
            peer.write_all(b"HTTP/1.1 200 Connection Established\r\n").await.unwrap();
            peer.shutdown().await.unwrap();
            head
        },
    );
    assert_eq!(head, "CONNECT example.test:8443 HTTP/1.1\r\nHost: example.test:8443\r\n\r\n");
    let error = connection.err().expect("incomplete proxy reply");
    assert_eq!(error.to_string(), "net/http: unexpected EOF reading proxy CONNECT response");
}

#[tokio::test]
async fn memory_connect_closed_stream_preserves_the_write_error_kind() {
    let (settings, peer) = one_memory_connection(
        settings(Some("http://proxy.example:3128".to_string()), Duration::ZERO),
        "proxy.example:3128",
    );
    drop(peer);
    let error = settings.connect(http::Uri::from_static("https://example.test/")).await.err().unwrap();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::BrokenPipe);
}

#[tokio::test]
async fn memory_dial_cancellation_keeps_the_typed_error() {
    let mut settings = settings(None, Duration::ZERO);
    settings.dial = Arc::new(|ctx, network, address| {
        assert_eq!((network.as_str(), address.as_str()), ("tcp", "catalog.example:80"));
        assert!(!ctx.is_cancelled());
        ctx.cancel();
        Box::pin(async move {
            ctx.cancelled().await;
            Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "dial canceled").into())
        })
    });
    let error = settings.connect(http::Uri::from_static("http://catalog.example/")).await.err().unwrap();
    let interrupted = error.downcast_ref::<std::io::Error>().unwrap();
    assert_eq!(interrupted.kind(), std::io::ErrorKind::Interrupted);
    assert_eq!(interrupted.to_string(), "dial canceled");
}

#[tokio::test]
async fn memory_connector_refuses_an_unsupported_target_or_proxy_before_dialing() {
    let mut settings = settings(Some("https://proxy.example:3128".to_string()), Duration::ZERO);
    settings.dial = Arc::new(|_, _, _| panic!("unsupported scheme must be rejected first"));
    for (uri, expected) in [
        ("ftp://example.test/", "net/http: unsupported protocol scheme \"ftp\""),
        ("/relative", "net/http: unsupported protocol scheme \"\""),
        ("http://example.test/", "net/http: proxy scheme \"https\" is not supported"),
    ] {
        let error = settings.connect(http::Uri::from_static(uri)).await.err().unwrap();
        assert_eq!(error.to_string(), expected);
    }
}

#[tokio::test]
async fn a_plain_http_request_goes_to_the_proxy_in_absolute_form() {
    let (proxy, address) = listener().await;
    let connected = settings(Some(format!("http://{address}")), Duration::ZERO).connect("http://example.test/".parse().unwrap()).await.unwrap();
    assert!(connected.via_proxy && !connected.negotiated_h2);
    proxy.accept().await.unwrap();
}

#[tokio::test]
async fn a_proxy_that_cannot_be_dialed_or_speaks_another_scheme_fails_the_connection() {
    let (closed, address) = listener().await;
    drop(closed);
    let refused = settings(Some(format!("http://{address}")), Duration::ZERO).connect("http://example.test/".parse().unwrap()).await;
    assert!(refused.is_err());
    let secure = settings(Some("https://127.0.0.1:1".to_string()), Duration::ZERO).connect("http://example.test/".parse().unwrap()).await.err().unwrap();
    assert_eq!(secure.to_string(), "net/http: proxy scheme \"https\" is not supported");
}

/// A proxy that answers the CONNECT with `answer` and then (when it is a 200) runs the TLS server of the target.
async fn tunnel_proxy(answer: &'static str) -> std::net::SocketAddr {
    let (proxy, address) = listener().await;
    tokio::spawn(async move {
        let (mut tcp, _) = proxy.accept().await.unwrap();
        let mut seen = Vec::new();
        let mut byte = [0u8; 1];
        while !seen.ends_with(b"\r\n\r\n") {
            tcp.read_exact(&mut byte).await.unwrap();
            seen.push(byte[0]);
        }
        tcp.write_all(answer.as_bytes()).await.unwrap();
        if answer.starts_with("HTTP/1.1 200") {
            let chain = CertificateDer::pem_slice_iter(VALID_CRT).collect::<Result<Vec<_>, _>>().unwrap();
            let key = PrivateKeyDer::from_pem_slice(VALID_KEY).unwrap();
            let config = rustls::ServerConfig::builder().with_no_client_auth().with_single_cert(chain, key).unwrap();
            let _ = tokio_rustls::TlsAcceptor::from(Arc::new(config)).accept(tcp).await;
        }
    });
    address
}

#[tokio::test]
async fn an_https_target_is_reached_through_a_connect_tunnel_and_a_refused_tunnel_is_an_error() {
    install_provider();
    let address = tunnel_proxy("HTTP/1.1 200 Connection established\r\n\r\n").await;
    let connected = settings(Some(format!("http://{address}")), Duration::from_secs(10)).connect("https://node2:443/".parse().unwrap()).await.unwrap();
    assert!(!connected.via_proxy && !connected.negotiated_h2);
    let refusing = tunnel_proxy("HTTP/1.1 403 Forbidden\r\n\r\n").await;
    let error = settings(Some(format!("http://{refusing}")), Duration::from_secs(10)).connect("https://node2:443/".parse().unwrap()).await.err().unwrap();
    assert!(error.to_string().contains("proxy CONNECT to node2:443 failed"), "{error}");
}

#[tokio::test]
async fn a_server_that_never_answers_the_tls_hello_hits_the_handshake_timeout() {
    let (silent, address) = listener().await;
    let keep = tokio::spawn(async move { silent.accept().await.map(|(tcp, _)| tcp) });
    let error = settings(None, Duration::from_millis(100)).connect(format!("https://127.0.0.1:{}/", address.port()).parse().unwrap()).await.err().unwrap();
    assert_eq!(error.to_string(), "net/http: TLS handshake timeout");
    drop(keep);
}

#[tokio::test]
async fn without_a_handshake_timeout_a_server_that_is_not_tls_fails_with_the_reference_text() {
    let (plain, address) = listener().await;
    tokio::spawn(async move {
        let (mut tcp, _) = plain.accept().await.unwrap();
        let mut hello = [0u8; 5];
        tcp.read_exact(&mut hello).await.unwrap();
        tcp.write_all(b"HTTP/1.0 400 Bad Request\r\n\r\nplain text on a TLS port\r\n").await.unwrap();
    });
    let error = settings(None, Duration::ZERO).connect(format!("https://127.0.0.1:{}/", address.port()).parse().unwrap()).await.err().unwrap();
    assert_eq!(error.to_string(), "tls: first record does not look like a TLS handshake");
}

#[tokio::test]
async fn a_plain_target_is_dialed_directly_and_a_loopback_target_never_goes_through_the_proxy() {
    let (target, address) = listener().await;
    let direct = settings(None, Duration::ZERO).connect(format!("http://127.0.0.1:{}/", address.port()).parse().unwrap()).await.unwrap();
    assert!(!direct.via_proxy);
    target.accept().await.unwrap();
    let (target, address) = listener().await;
    let skipping = settings(Some("http://127.0.0.1:1".to_string()), Duration::ZERO).connect(format!("http://127.0.0.1:{}/", address.port()).parse().unwrap()).await.unwrap();
    assert!(!skipping.via_proxy);
    target.accept().await.unwrap();
    let refused = settings(None, Duration::ZERO).connect("http://127.0.0.1:1/".parse().unwrap()).await;
    assert!(refused.err().unwrap().to_string().contains("connection refused"));
}

#[tokio::test]
async fn a_server_that_picks_http2_by_alpn_is_noted() {
    install_provider();
    let (server, address) = listener().await;
    tokio::spawn(async move {
        let (tcp, _) = server.accept().await.unwrap();
        let chain = CertificateDer::pem_slice_iter(VALID_CRT).collect::<Result<Vec<_>, _>>().unwrap();
        let key = PrivateKeyDer::from_pem_slice(VALID_KEY).unwrap();
        let mut config = rustls::ServerConfig::builder().with_no_client_auth().with_single_cert(chain, key).unwrap();
        config.alpn_protocols = vec![b"h2".to_vec()];
        let _held = tokio_rustls::TlsAcceptor::from(Arc::new(config)).accept(tcp).await;
        tokio::time::sleep(Duration::from_secs(5)).await;
    });
    let mut roots = rustls::RootCertStore::empty();
    for certificate in CertificateDer::pem_slice_iter(CA1) {
        roots.add(certificate.unwrap()).unwrap();
    }
    let mut with_h2 = settings(None, Duration::from_secs(10));
    with_h2.tls = Arc::new(new_client_config(&TlsConfig { root_c_as: Some(roots), ..Default::default() }, true).unwrap());
    // the certificate names node2, the dial goes to the listener by the loopback address through the name `localhost`
    let connected = with_h2.connect(format!("https://localhost:{}/", address.port()).parse().unwrap()).await.unwrap();
    assert!(connected.negotiated_h2);
}

#[tokio::test]
async fn a_host_that_is_no_server_name_cannot_be_handshaken() {
    let (client, _server) = tokio::io::duplex(64);
    let error = settings(None, Duration::ZERO).handshake("not a name", Box::new(client)).await.err().unwrap();
    assert!(error.to_string().starts_with("tls: invalid server name \"not a name\""), "{error}");
}

/// Several providers are built into a process of the whole workspace: the one the tests use is named once.
fn install_provider() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}
