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

#[path = "server_tests/listener_init_and_shutdown.rs"]
mod listener_init_and_shutdown;
#[path = "server_tests/http2_tls_and_fallback.rs"]
mod http2_tls_and_fallback;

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

fn switching_protocols() -> Response<Body> {
    Response::builder()
        .status(101)
        .header("connection", "upgrade")
        .header("upgrade", "websocket")
        .body(Body::empty())
        .unwrap()
}
