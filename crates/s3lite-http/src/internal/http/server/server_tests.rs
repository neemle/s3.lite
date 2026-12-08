use axum::{Router, body::Body, routing::get};
use bytes::Bytes;
use futures::future::BoxFuture;
use http::{Request, Response};
use http_body_util::{BodyExt, Full};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream};
use tokio::sync::{Mutex, mpsc};
use tokio_util::sync::CancellationToken;

use super::*;
use crate::internal::http::front::FrontBody;
use crate::internal::http::listener::AcceptResult;
use crate::internal::http::{ConnMeta, new_server};

const BIND: &str = "192.0.2.4:9000";
const PEER: &str = "192.0.2.5:41280";
const GET: &[u8] = b"GET /missing HTTP/1.1\r\nHost: gateway\r\nConnection: close\r\n\r\n";

struct MemoryListener(Arc<HttpListener>);

impl MemoryListener {
    fn new() -> Self {
        let (send, receive) = mpsc::channel(8);
        let close = CancellationToken::new();
        Self(Arc::new(HttpListener {
            opts: TCPOptions::default(),
            listeners: Default::default(),
            addrs: vec![BIND.parse().unwrap()],
            accept_ch_tx: send,
            accept_ch: Mutex::new(receive),
            ctx_done_ch: close.clone(),
            ctx_canceler: close,
        }))
    }

    fn open(&self) -> DuplexStream {
        let (upstream, conn) = tokio::io::duplex(8192);
        let accepted = AcceptResult {
            conn: Some(Box::new(conn)),
            remote: Some(PEER.parse().unwrap()),
            local: Some(BIND.parse().unwrap()),
            err: None,
        };
        assert!(self.0.accept_ch_tx.try_send(accepted).is_ok());
        upstream
    }

    async fn exchange(&self, request: &[u8]) -> String {
        let mut stream = self.open();
        stream.write_all(request).await.unwrap();
        read_reply(&mut stream).await
    }
}

async fn read_reply(stream: &mut DuplexStream) -> String {
    let mut reply = String::new();
    tokio::time::timeout(Duration::from_secs(2), stream.read_to_string(&mut reply)).await.unwrap().unwrap();
    reply
}

#[async_trait::async_trait]
impl ListenerFactory for MemoryListener {
    async fn listen(
        &self,
        _ctx: &Ctx,
        addresses: &[String],
        _options: TCPOptions,
    ) -> (Option<Arc<HttpListener>>, Vec<Option<Error>>) {
        let bound = addresses.iter().map(|address| (address != BIND).then(|| anyhow!("address unavailable"))).collect();
        (Some(self.0.clone()), bound)
    }
}

async fn launch(server: &Server, listener: &MemoryListener) -> tokio::task::JoinHandle<Result<()>> {
    let serve =
        server.initialize_with_listener(&Ctx::background(), |_, error| panic!("{error}"), listener).await.unwrap();
    tokio::spawn(serve())
}

async fn stop(server: &Server, running: tokio::task::JoinHandle<Result<()>>) {
    server.shutdown().unwrap();
    let stopped = tokio::time::timeout(Duration::from_secs(2), running).await.unwrap().unwrap();
    assert_eq!(stopped.unwrap_err().to_string(), "invalid argument");
}

#[tokio::test]
async fn initialization_keeps_successful_listeners_and_reports_only_failed_addresses() {
    let server = new_server(vec!["192.0.2.9:9000".into(), BIND.into()]);
    assert_eq!(server.shutdown().unwrap_err().to_string(), "http: Server closed");
    let listener = MemoryListener::new();
    let reported = std::sync::Mutex::new(Vec::new());
    let initialized = server
        .initialize_with_listener(
            &Ctx::background(),
            |address, error| {
                reported.lock().unwrap().push((address.to_owned(), error.to_string()));
            },
            &listener,
        )
        .await;
    assert!(initialized.is_ok());
    assert_eq!(reported.into_inner().unwrap(), [("192.0.2.9:9000".to_owned(), "address unavailable".to_owned())]);
    assert_eq!(server.listener.lock().as_ref().unwrap().addr(), BIND.parse::<std::net::SocketAddr>().unwrap());
    server.shutdown().unwrap();
    assert!(listener.0.ctx_done_ch.is_cancelled());
    assert_eq!(server.shutdown().unwrap_err().to_string(), "http: Server closed");
}

#[tokio::test]
async fn serve_reports_missing_handler_and_unusable_tls_configuration() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    let running = launch(&server, &listener).await;
    let result = running.await.unwrap();
    assert_eq!(result.unwrap_err().to_string(), "http: nil Handler");
    server.use_fallback(super::super::not_found_fallback());
    server.use_tls_config(Some(ServerTlsConfig::default()));
    let running = launch(&server, &listener).await;
    let result = running.await.unwrap();
    assert!(result.unwrap_err().to_string().contains("neither certificate nor get_certificate"));
}

#[test]
fn server_options_update_the_configuration_used_to_serve_requests() {
    let mut server = new_server(vec![BIND.into()]);
    let ctx = Ctx::background().child();
    server
        .use_idle_timeout(Duration::from_secs(12))
        .use_read_timeout(Duration::from_secs(8))
        .use_read_header_timeout(Duration::from_secs(3))
        .use_write_timeout(Duration::from_secs(10))
        .use_tcp_options(TCPOptions { idle_timeout: Duration::from_secs(40), ..Default::default() })
        .use_base_context(&ctx);
    let configured = server.http_server.lock();
    assert_eq!(configured.idle_timeout, Duration::from_secs(12));
    assert_eq!(configured.read_timeout, Duration::from_secs(8));
    assert_eq!(configured.read_header_timeout, Duration::from_secs(3));
    assert_eq!(configured.write_timeout, Duration::from_secs(10));
    assert_eq!(server.tcp_options.idle_timeout, Duration::from_secs(40));
    let token = configured.base_context.as_ref().unwrap()();
    assert!(!token.is_cancelled());
    ctx.cancel();
    assert!(token.is_cancelled());
}

struct Front;

impl FrontService for Front {
    fn serve(&self, request: Request<hyper::body::Incoming>) -> BoxFuture<'static, Response<FrontBody>> {
        Box::pin(async move {
            let meta = request.extensions().get::<ConnMeta>().unwrap();
            assert_eq!(meta.remote, PEER);
            assert!(!meta.req_ctx.is_cancelled());
            assert_eq!(meta.source_trust.policy(), crate::internal::handlers::SourceIPTrust::TrustNoPeer);
            assert_ne!(request.uri().path(), "/front-panic", "front failed after admission");
            let body = Full::new(Bytes::from_static(b"front response")).map_err(|never| match never {}).boxed_unsync();
            Response::new(body)
        })
    }
}

#[tokio::test]
async fn http_dispatches_claimed_surfaces_before_the_front_service() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    let ops = Router::new().route("/ops/readiness", get(|| async { "ready" }));
    let filter: super::super::ClaimFn = Arc::new(|_, _, headers| headers.contains_key("x-ops-route"));
    let (trust, _) = SourceTrust::lookup("none");
    server
        .use_fallback(super::super::not_found_fallback())
        .use_surfaces(vec![Surface::filtered("ops", &["/ops/"], filter, ops)])
        .use_source_trust(Arc::new(trust))
        .use_front_service(Arc::new(Front));
    let running = launch(&server, &listener).await;
    let request = b"GET /ops/readiness HTTP/1.1\r\nHost: gateway\r\nx-ops-route: on\r\nConnection: close\r\n\r\n";
    let reply = listener.exchange(request).await;
    assert!(reply.starts_with("HTTP/1.1 200 ") && reply.ends_with("ready"), "{reply:?}");
    let reply = listener.exchange(b"GET /ops/readiness HTTP/1.1\r\nHost: gateway\r\nConnection: close\r\n\r\n").await;
    assert!(reply.ends_with("front response"));
    let reply = listener.exchange(b"GET /front-panic HTTP/1.1\r\nHost: gateway\r\nConnection: close\r\n\r\n").await;
    assert!(reply.starts_with("HTTP/1.1 500 "));
    assert_eq!(server.get_request_count(), 0);
    stop(&server, running).await;
}

#[tokio::test]
async fn fallback_rejects_unknown_expectations_and_closes_after_an_unread_body() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    server.use_fallback(Router::new().fallback(|| async { "reply without reading the upload" }));
    let running = launch(&server, &listener).await;
    let cases = [
        ("another-token", "417 Expectation Failed", ""),
        ("100-continue", "200 OK", "reply without reading the upload"),
    ];
    for (expect, status, body) in cases {
        let request =
            format!("POST /object HTTP/1.1\r\nHost: gateway\r\nContent-Length: 4\r\nExpect: {expect}\r\n\r\n");
        let reply = listener.exchange(request.as_bytes()).await;
        assert!(reply.starts_with(&format!("HTTP/1.1 {status}\r\n")), "{reply:?}");
        assert!(reply.contains("connection: close\r\n"));
        assert_eq!(reply.split_once("\r\n\r\n").unwrap().1, body);
    }
    stop(&server, running).await;
}

#[tokio::test]
async fn a_zero_length_upload_with_expect_does_not_close_the_http1_connection() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    server.use_fallback(Router::new().fallback(|| async { "received" }));
    let running = launch(&server, &listener).await;
    let io = hyper_util::rt::TokioIo::new(listener.open());
    let (mut send, connection) = hyper::client::conn::http1::handshake(io).await.unwrap();
    let driving = tokio::spawn(connection);
    for key in ["/one", "/two"] {
        let request = Request::put(key)
            .header("host", "gateway")
            .header("expect", "100-continue")
            .header("content-length", 0)
            .body(http_body_util::Empty::<Bytes>::new())
            .unwrap();
        let response = tokio::time::timeout(Duration::from_secs(2), send.send_request(request)).await.unwrap().unwrap();
        assert_eq!(response.status(), 200);
        assert!(!response.headers().contains_key("connection"));
        assert_eq!(response.into_body().collect().await.unwrap().to_bytes(), "received");
    }
    drop(send);
    driving.await.unwrap().unwrap();
    stop(&server, running).await;
}

#[tokio::test]
async fn fallback_reads_request_body_and_logs_panics_before_returning_500() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    let lines = Arc::new(std::sync::Mutex::new(Vec::new()));
    let received = lines.clone();
    server.use_custom_logger(Arc::new(move |line| received.lock().unwrap().push(line.to_owned())));
    server.use_fallback(Router::new().fallback(|request: Request<Body>| async move {
        assert_ne!(request.uri().path(), "/broken", "fallible fallback");
        axum::body::to_bytes(request.into_body(), 1024).await.unwrap()
    }));
    let running = launch(&server, &listener).await;
    let request = concat!(
        "POST /object HTTP/1.1\r\nHost: gateway\r\nContent-Length: 4\r\n",
        "Expect: 100-continue\r\nConnection: close\r\n\r\ndata"
    );
    let reply = listener.exchange(request.as_bytes()).await;
    assert!(reply.contains("HTTP/1.1 200 ") && reply.ends_with("data"), "{reply:?}");
    let request = b"GET /broken HTTP/1.1\r\nHost: gateway\r\nConnection: close\r\n\r\n";
    let reply = listener.exchange(request).await;
    assert!(reply.starts_with("HTTP/1.1 500 ") && reply.ends_with("Internal Server Error\n"));
    assert!(lines.lock().unwrap().iter().any(|line| line.contains("panic serving") && line.contains("/broken")));
    assert_eq!(server.get_request_count(), 0);
    stop(&server, running).await;
}

#[tokio::test]
async fn the_default_listener_reports_an_invalid_address_without_opening_a_socket() {
    let server = new_server(vec!["127.0.0.1:invalid-port".into()]);
    let reported = std::sync::Mutex::new(Vec::new());
    let result = server
        .initialize(&Ctx::background(), |address, _error| reported.lock().unwrap().push(address.to_owned()))
        .await;
    assert_eq!(result.err().unwrap().to_string(), "no available interface found");
    assert_eq!(reported.into_inner().unwrap(), ["127.0.0.1:invalid-port"]);
}

#[tokio::test]
async fn front_service_refuses_an_unsupported_expectation_without_calling_the_handler() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    server.use_fallback(super::super::not_found_fallback()).use_front_service(Arc::new(Front));
    let running = launch(&server, &listener).await;
    let request = b"POST /item HTTP/1.1\r\nHost: gateway\r\nContent-Length: 4\r\nExpect: later\r\n\r\n";
    let reply = listener.exchange(request).await;
    assert!(reply.starts_with("HTTP/1.1 417 ") && reply.contains("connection: close\r\n"), "{reply:?}");
    assert_eq!(server.get_request_count(), 0);
    stop(&server, running).await;
}

#[tokio::test]
async fn after_shutdown_existing_connections_receive_unavailable_for_every_service() {
    for service in ["surface", "front", "fallback"] {
        let listener = MemoryListener::new();
        let mut server = new_server(vec![BIND.into()]);
        server.use_fallback(super::super::not_found_fallback());
        match service {
            "surface" => {
                let routes = Router::new().route("/missing", get(|| async { "surface" }));
                server.use_surfaces(vec![Surface::new("test-surface", &["/missing"], routes)]);
            }
            "front" => {
                server.use_front_service(Arc::new(Front));
            }
            _ => {}
        }
        let (new, mut accepted) = mpsc::unbounded_channel();
        server.http_server.get_mut().conn_state = Some(Arc::new(move |_, state| {
            if state == ConnState::StateNew {
                let _ = new.send(());
            }
        }));
        let running = launch(&server, &listener).await;
        let mut stream = listener.open();
        tokio::time::timeout(Duration::from_secs(2), accepted.recv()).await.unwrap().unwrap();
        stop(&server, running).await;
        stream.write_all(GET).await.unwrap();
        let reply = read_reply(&mut stream).await;
        assert!(reply.starts_with("HTTP/1.1 503 ") && reply.contains("retry-after: 60\r\n"), "{service}: {reply:?}");
    }
}

#[tokio::test]
async fn fallback_sends_the_ported_not_found_response_and_retains_the_base_context() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    let ctx = Ctx::background().child();
    server.use_base_context(&ctx).use_read_header_timeout(Duration::from_secs(2));
    server.use_fallback(super::super::not_found_fallback());
    server.http_server.get_mut().max_header_bytes = 4096;
    let running = launch(&server, &listener).await;
    let reply = listener.exchange(GET).await;
    assert!(reply.starts_with("HTTP/1.1 404 ") && reply.ends_with("404 page not found\n"));
    assert!(reply.contains("content-type: text/plain; charset=utf-8\r\n"));
    stop(&server, running).await;
    ctx.cancel();
}

fn server_certificate() -> Arc<s3lite_tlskit::TlsCertificate> {
    let cert = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/valid.crt"));
    let key = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/valid.key"));
    Arc::new(s3lite_tlskit::TlsCertificate::from_pem(cert, key).unwrap())
}

async fn http2_request(
    client: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
    uri: &'static str,
) -> (http::StatusCode, Bytes) {
    let io = hyper_util::rt::TokioIo::new(client);
    let (mut send, connection) =
        hyper::client::conn::http2::handshake(hyper_util::rt::TokioExecutor::new(), io).await.unwrap();
    let driving = tokio::spawn(connection);
    let request =
        Request::get(uri).header("expect", "not-used-by-h2").body(http_body_util::Empty::<Bytes>::new()).unwrap();
    let response = send.send_request(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let content = body.collect().await.unwrap().to_bytes();
    drop(send);
    let _ = driving.await.unwrap();
    (parts.status, content)
}

fn tls_connector(insecure_skip_verify: bool) -> tokio_rustls::TlsConnector {
    let config = crate::internal::http::TlsConfig {
        insecure_skip_verify,
        root_c_as: Some(rustls::RootCertStore::empty()),
        ..Default::default()
    };
    tokio_rustls::TlsConnector::from(Arc::new(crate::internal::http::new_client_config(&config, true).unwrap()))
}

#[tokio::test]
async fn alpn_http2_routes_normally_and_exposes_tls_state_in_callbacks() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    let config = ServerTlsConfig {
        certificate: Some(server_certificate()),
        alpn_protocols: vec!["h2".into()],
        ..Default::default()
    };
    server.use_tls_config(Some(config)).use_fallback(Router::new().fallback(|request: Request<Body>| async move {
        let meta = request.extensions().get::<ConnMeta>().unwrap();
        assert_eq!(meta.tls.as_ref().unwrap().negotiated_protocol, "h2");
        assert_eq!(meta.take_upgrade().err().unwrap().to_string(), "http: HTTP/2 connections cannot be upgraded");
        "h2 response"
    }));
    let (active, mut recorded) = mpsc::unbounded_channel();
    server.http_server.get_mut().conn_state = Some(Arc::new(move |connection, state| {
        if state == ConnState::StateActive {
            let _ = active.send(connection.downcast_ref::<s3lite_tlskit::TlsConnInfo>().unwrap().server_name.clone());
        }
    }));
    let running = launch(&server, &listener).await;
    let client = tls_connector(true).connect("node1".try_into().unwrap(), listener.open()).await.unwrap();
    let request = http2_request(client, "https://node1/item");
    let (status, content) = tokio::time::timeout(Duration::from_secs(2), request).await.unwrap();
    assert_eq!(status, http::StatusCode::OK);
    assert_eq!(content, "h2 response");
    assert_eq!(recorded.try_recv().unwrap(), "node1");
    stop(&server, running).await;
}

#[tokio::test]
async fn prior_knowledge_http2_accepts_requests_on_a_plain_connection() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    server.use_fallback(super::super::not_found_fallback());
    let running = launch(&server, &listener).await;
    let request = http2_request(listener.open(), "http://node1/item");
    let (status, body) = tokio::time::timeout(Duration::from_secs(2), request).await.unwrap();
    assert_eq!(status, http::StatusCode::NOT_FOUND);
    assert_eq!(body, "404 page not found\n");
    stop(&server, running).await;
}

#[tokio::test]
async fn a_protocol_switch_hands_the_buffered_and_live_stream_to_the_handler() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    let (record, mut received) = mpsc::unbounded_channel();
    server.use_fallback(Router::new().fallback(move |request: Request<Body>| {
        let record = record.clone();
        async move {
            let meta = request.extensions().get::<ConnMeta>().unwrap();
            record.send((meta.take_upgrade().unwrap(), meta.conn_ctx.clone())).ok().unwrap();
            switching_protocols()
        }
    }));
    let running = launch(&server, &listener).await;
    let mut upstream = listener.open();
    let head = "GET /grid HTTP/1.1\r\nHost: gateway\r\nConnection: upgrade\r\n";
    let request = format!("{head}Upgrade: websocket\r\nExpect: 100-continue\r\n\r\nfirst");
    upstream.write_all(request.as_bytes()).await.unwrap();
    let (handover, ctx) = tokio::time::timeout(Duration::from_secs(2), received.recv()).await.unwrap().unwrap();
    let mut handed = tokio::time::timeout(Duration::from_secs(2), handover).await.unwrap().unwrap();
    assert_eq!(handed.buffered, b"first");
    assert!(!ctx.is_cancelled());
    handed.io.write_all(b"after upgrade").await.unwrap();
    drop(handed);
    let response = read_reply(&mut upstream).await;
    assert!(response.starts_with("HTTP/1.1 101 ") && response.ends_with("after upgrade"), "{response:?}");
    assert!(ctx.is_cancelled());
    stop(&server, running).await;
}

fn switching_protocols() -> Response<Body> {
    Response::builder()
        .status(101)
        .header("connection", "upgrade")
        .header("upgrade", "websocket")
        .body(Body::empty())
        .unwrap()
}

#[tokio::test]
async fn a_plain_http_request_on_the_tls_listener_is_reported_without_serving_it() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    server.use_fallback(super::super::not_found_fallback());
    server.use_tls_config(Some(ServerTlsConfig { certificate: Some(server_certificate()), ..Default::default() }));
    let (log, mut logged) = mpsc::unbounded_channel();
    server.use_custom_logger(Arc::new(move |line| {
        let _ = log.send(line.to_owned());
    }));
    let running = launch(&server, &listener).await;
    let reply = listener.exchange(GET).await;
    assert!(reply.starts_with("HTTP/1.0 400 ") && reply.contains("HTTP request to an HTTPS server"));
    let line = tokio::time::timeout(Duration::from_secs(2), logged.recv()).await.unwrap().unwrap();
    assert!(line.contains(PEER) && line.contains("first record does not look like a TLS handshake"));
    assert_eq!(server.get_request_count(), 0);
    stop(&server, running).await;
}

#[tokio::test]
async fn a_handshake_error_is_reported_for_certificate_selection_and_verification() {
    let missing = ServerTlsConfig {
        get_certificate: Some(Arc::new(|_| Err(anyhow!("no certificate for node1")))),
        ..Default::default()
    };
    let unknown_issuer = ServerTlsConfig { certificate: Some(server_certificate()), ..Default::default() };
    for (config, expected) in [(missing, "no certificate for node1"), (unknown_issuer, "UnknownCA")] {
        let listener = MemoryListener::new();
        let mut server = new_server(vec![BIND.into()]);
        server.use_fallback(super::super::not_found_fallback()).use_tls_config(Some(config));
        let (report, mut errors) = mpsc::unbounded_channel();
        server.use_custom_logger(Arc::new(move |error| {
            let _ = report.send(error.to_owned());
        }));
        let running = launch(&server, &listener).await;
        let connector = tls_connector(false);
        let result = connector.connect("node1".try_into().unwrap(), listener.open()).await;
        assert!(result.is_err());
        let error = tokio::time::timeout(Duration::from_secs(2), errors.recv()).await.unwrap().unwrap();
        assert!(error.contains(expected), "{error}");
        stop(&server, running).await;
    }
}

#[tokio::test]
async fn an_idle_peer_and_malformed_http1_request_both_end_the_connection() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    server.use_fallback(super::super::not_found_fallback()).use_idle_timeout(Duration::from_millis(15));
    let running = launch(&server, &listener).await;
    let mut silent = listener.open();
    assert!(read_reply(&mut silent).await.is_empty());
    let reply = listener.exchange(b"GET /item HTTP/1.1\r\ninvalid-header\r\n\r\n").await;
    assert!(reply.starts_with("HTTP/1.1 400 "), "{reply:?}");
    stop(&server, running).await;
}

#[test]
fn detached_request_metadata_has_contexts_without_claiming_peer_or_tls_information() {
    let meta = ConnMeta::detached();
    assert!(meta.remote.is_empty());
    assert!(meta.tls.is_none());
    assert!(!meta.conn_ctx.is_cancelled() && !meta.req_ctx.is_cancelled());
    meta.log("request did not arrive on a server connection");
}
