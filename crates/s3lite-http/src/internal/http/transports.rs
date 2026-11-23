//! PORT OF go-src/internal/http/transports.go (203 lines)
#![warn(unused_must_use)]
use anyhow::{anyhow, bail};
use bytes::Bytes;
use crate::internal::http::headers;
use crate::internal::http::dial_dnscache::{Conn, LookupHost, dial_context_with_lookup_host, net_join_host_port};
use crate::internal::http::dial_linux::{DialContext, new_internode_dial_context};
use crate::internal::http::listener::TCPOptions;
use crate::internal::http::tlsconf::new_client_config;
use crate::internal::http::tlsverify::{go_dial_error, go_tls_connect_error};
use crate::prelude::{Error, Result};
use s3lite_tlskit::config::TlsConfig;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use http_body_util::BodyExt as _;
use async_trait::async_trait;
use tokio_util::sync::CancellationToken;
use s3lite_ctx::Ctx;
use futures::future::BoxFuture;
use futures::FutureExt;
use http_body_util::BodyExt as _;

// ---- stand-ins for Go's net/http client + crypto/tls types ----

// http.RoundTripper and the request / response types it works on: one transport abstraction for every layer.
pub use s3lite_kernel::domain::kernel::roundtrip::{
    async_reader_body, body_reader, collect_response, empty_body, full_body, ReqBody, round_trip_ctx, DEFAULT_TRANSPORT,
    HttpRequest, HttpResponse, RoundTripper,
};

// x509.CertPool
pub(crate) type X509CertPool = rustls::RootCertStore;

// http.Transport (only the fields used here)
#[derive(Default)]
pub struct Transport {
    pub proxy_from_environment: bool, // Proxy: http.ProxyFromEnvironment
    pub dial_context: Option<DialContext>,
    pub max_idle_conns_per_host: i32,
    pub write_buffer_size: usize,
    pub read_buffer_size: usize,
    pub idle_conn_timeout: Duration,
    pub response_header_timeout: Duration,
    pub tls_handshake_timeout: Duration,
    pub tls_client_config: Option<Box<TlsConfig>>,
    pub force_attempt_http2: bool,
    pub disable_compression: bool,
    // Rust-only: the connection pool (hyper client), built from the fields above on the first RoundTrip.
    pool: TransportPool,
}

// A copy of a Transport is configured independently (Go copies the struct before `tr.Field = ..` tweaks), so it
// starts with its own, empty connection pool.
impl Clone for Transport {
    fn clone(&self) -> Self {
        Transport {
            proxy_from_environment: self.proxy_from_environment,
            dial_context: self.dial_context.clone(),
            max_idle_conns_per_host: self.max_idle_conns_per_host,
            write_buffer_size: self.write_buffer_size,
            read_buffer_size: self.read_buffer_size,
            idle_conn_timeout: self.idle_conn_timeout,
            response_header_timeout: self.response_header_timeout,
            tls_handshake_timeout: self.tls_handshake_timeout,
            tls_client_config: self.tls_client_config.clone(),
            force_attempt_http2: self.force_attempt_http2,
            disable_compression: self.disable_compression,
            pool: TransportPool::default(),
        }
    }
}

#[async_trait]
impl RoundTripper for Transport {
    // The streaming exchange: the request body is streamed from the caller, the response body to the caller (no
    // gzip decoding, the caller sees the bytes the peer sent).
    async fn round_trip_streaming(&self, req: http::Request<ReqBody>) -> Result<http::Response<ReqBody>> {
        let (parts, body) = req.into_parts();
        let (sent_tx, sent_rx) = tokio::sync::oneshot::channel::<()>();
        let body: ReqBody = SentSignal::new(body, sent_tx).boxed_unsync();
        let resp = self.send(hyper::Request::from_parts(parts, body), Some(sent_rx)).await?;
        Ok(resp.map(|body| body.map_err(std::io::Error::other).boxed_unsync()))
    }

    // The buffered exchange: the response body is read to the end here and a gzip body decoded.
    async fn round_trip_stream(&self, req: http::Request<ReqBody>) -> Result<HttpResponse> {
        use http_body_util::BodyExt;
        let (mut parts, body) = req.into_parts();
        // Transport.DisableCompression == false: ask for gzip and transparently decode it (Go does the same unless
        // the caller set Accept-Encoding or Range itself).
        let mut gunzip = false;
        if !self.disable_compression
            && parts.method != http::Method::HEAD
            && !parts.headers.contains_key(http::header::ACCEPT_ENCODING)
            && !parts.headers.contains_key(http::header::RANGE)
        {
            parts.headers.insert(http::header::ACCEPT_ENCODING, http::HeaderValue::from_static("gzip"));
            gunzip = true;
        }
        let (sent_tx, sent_rx) = tokio::sync::oneshot::channel::<()>();
        let body: ReqBody = SentSignal::new(body, sent_tx).boxed_unsync();
        let hreq = hyper::Request::from_parts(parts, body);
        let resp = self.send(hreq, Some(sent_rx)).await?;
        let (mut parts, body) = resp.into_parts();
        let mut data = body.collect().await.map_err(|error| anyhow::Error::new(error).context("net/http: read response body"))?.to_bytes();
        if gunzip && parts.headers.get(http::header::CONTENT_ENCODING).map(|header_value| header_value.as_bytes().eq_ignore_ascii_case(b"gzip")).unwrap_or(false) {
            use std::io::Read;
            let mut out = Vec::new();
            flate2::read::MultiGzDecoder::new(&data[..]).read_to_end(&mut out)?;
            data = Bytes::from(out);
            parts.headers.remove(http::header::CONTENT_ENCODING);
            parts.headers.remove(http::header::CONTENT_LENGTH);
        }
        Ok(http::Response::from_parts(parts, data))
    }
}

// tlsClientSessionCacheSize is the cache size for client sessions.
pub(crate) static TLS_CLIENT_SESSION_CACHE_SIZE: usize = 100;

// WriteBufferSize 64KiB moving up from 4KiB default
pub const WRITE_BUFFER_SIZE: usize = 64 << 10;

// ReadBufferSize 64KiB moving up from 4KiB default
pub const READ_BUFFER_SIZE: usize = 64 << 10;

// ConnSettings - contains connection settings.
#[derive(Clone, Default)]
pub struct ConnSettings {
    pub dial_context: Option<DialContext>, // Custom dialContext, DialTimeout is ignored if this is already setup.
    pub lookup_host: Option<LookupHost>,   // Custom lookupHost, is nil on containerized deployments.
    pub dial_timeout: Duration,

    // TLS Settings
    pub root_c_as: Option<X509CertPool>,
    pub cipher_suites: Vec<u16>,

    // HTTP2
    pub enable_http2: bool,

    // TCP Options
    pub tcp_options: TCPOptions,
}

impl ConnSettings {
    pub fn get_default_transport(&self, mut max_idle_conns_per_host: i32) -> Transport {
        if max_idle_conns_per_host <= 0 {
            max_idle_conns_per_host = 1024;
        }

        let dial_context = self.dial_context.clone().unwrap_or_else(|| {
            dial_context_with_lookup_host(self.lookup_host.clone(), Some(new_internode_dial_context(self.dial_timeout, self.tcp_options.clone())))
        });

        let tls_client_config = TlsConfig {
            root_c_as: self.root_c_as.clone(),
            cipher_suites: self.cipher_suites.clone(),
            client_session_cache: TLS_CLIENT_SESSION_CACHE_SIZE,
            insecure_skip_verify: false,
            get_client_certificate: None,
        };

        // For more details about various values used here refer
        // https://golang.org/pkg/net/http/#Transport documentation
        let tr = Transport {
            proxy_from_environment: true,
            dial_context: Some(dial_context),
            max_idle_conns_per_host,
            write_buffer_size: WRITE_BUFFER_SIZE,
            read_buffer_size: READ_BUFFER_SIZE,
            idle_conn_timeout: Duration::from_secs(15),
            response_header_timeout: Duration::from_secs(15 * 60), // Conservative timeout is the default (for s3.lite internode)
            tls_handshake_timeout: Duration::from_secs(10),
            tls_client_config: Some(Box::new(tls_client_config)),
            force_attempt_http2: self.enable_http2,
            // Go net/http automatically unzip if content-type is
            // gzip disable this feature, as we are always interested
            // in raw stream.
            disable_compression: true,
            ..Default::default()
        };

        // https://github.com/golang/go/issues/23559
        // https://github.com/golang/go/issues/42534
        // https://github.com/golang/go/issues/43989
        // https://github.com/golang/go/issues/33425
        // https://github.com/golang/go/issues/29246
        // if tlsConfig != nil {
        // 	trhttp2, _ := http2.ConfigureTransports(tr)
        // 	if trhttp2 != nil {
        // 		// ReadIdleTimeout is the timeout after which a health check using ping
        // 		// frame will be carried out if no frame is received on the
        // 		// connection. 5 minutes is sufficient time for any idle connection.
        // 		trhttp2.ReadIdleTimeout = 5 * time.Minute
        // 		// PingTimeout is the timeout after which the connection will be closed
        // 		// if a response to Ping is not received.
        // 		trhttp2.PingTimeout = dialTimeout
        // 		// DisableCompression, if true, prevents the Transport from
        // 		// requesting compression with an "Accept-Encoding: gzip"
        // 		trhttp2.DisableCompression = true
        // 	}
        // }

        tr
    }

    // NewInternodeHTTPTransport returns transport for internode s3.lite connections.
    pub fn new_internode_http_transport(&self, max_idle_conns_per_host: i32) -> Box<dyn Fn() -> Arc<dyn RoundTripper> + Send + Sync> {
        let mut tr = self.get_default_transport(max_idle_conns_per_host);

        // Settings specific to internode requests.
        tr.tls_handshake_timeout = Duration::from_secs(15);

        let tr: Arc<Transport> = Arc::new(tr);
        Box::new(move || tr.clone() as Arc<dyn RoundTripper>)
    }

    // NewCustomHTTPProxyTransport is used only for proxied requests, specifically
    // only supports HTTP/1.1
    pub fn new_http_transport_with_timeout(&self, timeout: Duration) -> Transport {
        let mut tr = self.get_default_transport(0);

        // Settings specific to this transport.
        tr.response_header_timeout = timeout;
        tr
    }

    // NewHTTPTransportWithClientCerts returns a new http configuration used for
    // communicating with client cert authentication.
    pub async fn new_http_transport_with_client_certs(&self, ctx: CancellationToken, client_cert: &str, client_key: &str) -> Result<Transport> {
        let mut transport = self.new_http_transport_with_timeout(Duration::from_secs(60));
        if client_cert != "" && client_key != "" {
            // tls.LoadX509KeyPair is config::LoadX509KeyPair here (it yields the TlsCertificate the manager serves).
            let cert_manager = crate::pkg::certs::new_manager(&Ctx::from(&ctx), client_cert, client_key, crate::internal::config::load_x509_key_pair)?;
            cert_manager.update_reload_duration(Duration::from_secs(10));
            cert_manager.reload_on_signal(crate::pkg::certs::SIGHUP); // allow reloads upon SIGHUP
            transport.tls_client_config.as_mut().unwrap().get_client_certificate = Some(Arc::new(move || cert_manager.get_client_certificate()));
        }
        Ok(transport)
    }

    // NewRemoteTargetHTTPTransport returns a new http configuration
    // used while communicating with the remote replication targets.
    pub fn new_remote_target_http_transport(&self, insecure: bool) -> Box<dyn Fn() -> Arc<Transport> + Send + Sync> {
        let mut tr = self.get_default_transport(0);

        tr.tls_handshake_timeout = Duration::from_secs(10);
        tr.response_header_timeout = Duration::ZERO;
        tr.tls_client_config.as_mut().unwrap().insecure_skip_verify = insecure;

        let tr: Arc<Transport> = Arc::new(tr);
        Box::new(move || tr.clone())
    }
}

// uaTransport - User-Agent  transport
pub(crate) struct UaTransport {
    pub ua: String,
    pub rt: Arc<dyn RoundTripper>,
}

#[async_trait]
impl RoundTripper for UaTransport {
    async fn round_trip(&self, request: HttpRequest) -> Result<HttpResponse> {
        let mut req2 = request.clone();
        req2.headers_mut().insert(http::header::USER_AGENT, http::HeaderValue::from_str(&self.ua)?);
        self.rt.round_trip(req2).await
    }

    async fn round_trip_stream(&self, mut req: http::Request<ReqBody>) -> Result<HttpResponse> {
        req.headers_mut().insert(http::header::USER_AGENT, http::HeaderValue::from_str(&self.ua)?);
        self.rt.round_trip_stream(req).await
    }

    async fn round_trip_streaming(&self, mut req: http::Request<ReqBody>) -> Result<http::Response<ReqBody>> {
        req.headers_mut().insert(http::header::USER_AGENT, http::HeaderValue::from_str(&self.ua)?);
        self.rt.round_trip_streaming(req).await
    }
}

// WithUserAgent wraps an existing transport with custom User-Agent
pub fn with_user_agent(runtime: Arc<dyn RoundTripper>, get_ua: impl Fn() -> String) -> Arc<dyn RoundTripper> {
    Arc::new(UaTransport {
        ua: get_ua(),
        rt: runtime,
    })
}

// ---- Rust-only: the hyper based engine behind http.Transport ----
//
// net/http's Transport is a connection pool plus a dialer; here hyper-util's legacy Client is the pool and
// `transportConnector` is the dialer. Mapping of the knobs:
//   DialContext            -> the connector dials through it (DNS cache / lookup host / TCP options / dial timeout).
//   ProxyFromEnvironment   -> hyper-util proxy Matcher (HTTP_PROXY, HTTPS_PROXY, NO_PROXY; loopback is never
//                             proxied, like Go). http:// proxies only; plain targets use the absolute-form request,
//                             https targets a CONNECT tunnel. https:// and socks5:// proxies are not supported.
//   TLSClientConfig        -> tlsconf::NewClientConfig (rustls); TLSHandshakeTimeout bounds the handshake.
//   ForceAttemptHTTP2      -> ALPN offers h2; a connection that negotiates h2 is multiplexed (https only, as Go).
//   MaxIdleConnsPerHost / IdleConnTimeout -> the client pool (0 = Go's default of 2 idle conns per host / no limit).
//   ResponseHeaderTimeout  -> measured from the end of the request body (as Go) until the response headers arrive.
//   ReadBufferSize         -> hyper's exact read buffer size. WriteBufferSize has no equivalent: hyper writes
//                             headers and body chunks with vectored writes and has no sized write buffer.
//   DisableCompression     -> false: gzip is requested and decoded in the buffered RoundTrip only.

use hyper_util::client::legacy::connect::{Connected, Connection};

type HyperClient = hyper_util::client::legacy::Client<TransportConnector, ReqBody>;

struct PoolInner {
    client: HyperClient,
    proxy: Option<Arc<hyper_util::client::proxy::matcher::Matcher>>,
}

#[derive(Default)]
struct TransportPool(std::sync::Mutex<Option<Arc<PoolInner>>>);

// sentSignal - reports when the request body has been fully handed to the connection (or failed).
struct SentSignal {
    inner: ReqBody,
    tx: Option<tokio::sync::oneshot::Sender<()>>,
}

impl SentSignal {
    fn new(inner: ReqBody, sender: tokio::sync::oneshot::Sender<()>) -> SentSignal {
        SentSignal { inner, tx: Some(sender) }
    }
}

impl hyper::body::Body for SentSignal {
    type Data = Bytes;
    type Error = std::io::Error;
    fn poll_frame(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<Option<std::result::Result<hyper::body::Frame<Bytes>, std::io::Error>>> {
        let this = &mut *self;
        let polled = std::pin::Pin::new(&mut this.inner).poll_frame(cx);
        if let std::task::Poll::Ready(None) | std::task::Poll::Ready(Some(Err(_))) = &polled
            && let Some(sender) = this.tx.take() {
                let _ = sender.send(());
            }
        polled
    }
    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }
    fn size_hint(&self) -> hyper::body::SizeHint {
        self.inner.size_hint()
    }
}

impl Drop for SentSignal {
    fn drop(&mut self) {
        if let Some(sender) = self.tx.take() {
            let _ = sender.send(());
        }
    }
}

// transportConn - a dialed (and TLS wrapped) connection with what the pool needs to know about it.
pub(crate) struct TransportConn {
    io: hyper_util::rt::TokioIo<Conn>,
    via_proxy: bool,  // plain http through a forward proxy: absolute-form request line
    negotiated_h2: bool, // ALPN selected h2
}

impl hyper::rt::Read for TransportConn {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: hyper::rt::ReadBufCursor<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.io).poll_read(cx, buffer)
    }
}

impl hyper::rt::Write for TransportConn {
    fn poll_write(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.io).poll_write(cx, buffer)
    }
    fn poll_flush(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.io).poll_flush(cx)
    }
    fn poll_shutdown(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.io).poll_shutdown(cx)
    }
    fn is_write_vectored(&self) -> bool {
        self.io.is_write_vectored()
    }
    fn poll_write_vectored(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, bufs: &[std::io::IoSlice<'_>]) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.io).poll_write_vectored(cx, bufs)
    }
}

impl Connection for TransportConn {
    fn connected(&self) -> Connected {
        let mut connected = Connected::new();
        if self.via_proxy {
            connected = connected.proxy(true);
        }
        if self.negotiated_h2 {
            connected = connected.negotiated_h2();
        }
        connected
    }
}

struct TransportConnSettings {
    dial: DialContext,
    tls: Arc<rustls::ClientConfig>,
    tls_handshake_timeout: Duration,
    proxy: Option<Arc<hyper_util::client::proxy::matcher::Matcher>>,
}

#[derive(Clone)]
pub(crate) struct TransportConnector(Arc<TransportConnSettings>);

impl tower::Service<http::Uri> for TransportConnector {
    type Response = TransportConn;
    type Error = Error;
    type Future = BoxFuture<'static, Result<TransportConn>>;

    fn poll_ready(&mut self, _: &mut std::task::Context<'_>) -> std::task::Poll<std::result::Result<(), Error>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn call(&mut self, uri: http::Uri) -> Self::Future {
        let transport = self.0.clone();
        async move { transport.connect(uri).await }.boxed()
    }
}

fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host.trim_start_matches('[').trim_end_matches(']').parse::<std::net::IpAddr>().map(|ip| ip.is_loopback()).unwrap_or(false)
}

// proxyTunnel - HTTP CONNECT through a forward proxy (`c` is the connection to the proxy).
async fn proxy_tunnel(connection: &mut Conn, target: &str, auth: Option<&http::HeaderValue>) -> Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut request = format!("CONNECT {t} HTTP/1.1\r\nHost: {t}\r\n", t = target);
    if let Some(authorization) = auth {
        request.push_str(&format!("Proxy-Authorization: {}\r\n", authorization.to_str()?));
    }
    request.push_str("\r\n");
    connection.write_all(request.as_bytes()).await?;
    connection.flush().await?;
    let mut head: Vec<u8> = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > 16 << 10 {
            bail!("net/http: proxy CONNECT response too large");
        }
        if connection.read(&mut byte).await? == 0 {
            bail!("net/http: unexpected EOF reading proxy CONNECT response");
        }
        head.push(byte[0]);
    }
    let line = String::from_utf8_lossy(head.split(|&x| x == b'\n').next().unwrap_or_default()).trim().to_string();
    if line.split_whitespace().nth(1) != Some("200") {
        bail!("net/http: proxy CONNECT to {} failed: {}", target, line);
    }
    Ok(())
}

impl TransportConnSettings {
    async fn connect(&self, uri: http::Uri) -> Result<TransportConn> {
        let https = match uri.scheme_str() {
            Some("https") => true,
            Some("http") => false,
            other => bail!("net/http: unsupported protocol scheme {:?}", other.unwrap_or("")),
        };
        let host = bare_host(uri.host().ok_or_else(|| anyhow!("net/http: no Host in request URL"))?);
        let port = uri.port_u16().unwrap_or(if https { 443 } else { 80 });
        let target = net_join_host_port(&host, &port.to_string());
        let proxy = if is_loopback_host(&host) { None } else { self.proxy.as_ref().and_then(|proxy_matcher| proxy_matcher.intercept(&uri)) };
        let (connection, via_proxy) = self.dial_target(&target, https, proxy.as_ref()).await?;

        if !https {
            return Ok(TransportConn { io: hyper_util::rt::TokioIo::new(connection), via_proxy, negotiated_h2: false });
        }
        let stream = self.handshake(&host, connection).await?;
        let negotiated_h2 = stream.get_ref().1.alpn_protocol() == Some(b"h2".as_slice());
        Ok(TransportConn { io: hyper_util::rt::TokioIo::new(Box::new(stream) as Conn), via_proxy, negotiated_h2 })
    }

    // Dials the target, directly or through the forward proxy (a CONNECT tunnel for https); `true` when a plain http
    // request goes through the proxy (absolute-form request line).
    async fn dial_target(&self, target: &str, https: bool, proxy: Option<&hyper_util::client::proxy::matcher::Intercept>) -> Result<(Conn, bool)> {
        let ctx = CancellationToken::new();
        let Some(proxy) = proxy else {
            let connection = (self.dial)(ctx, "tcp".to_string(), target.to_string()).await.map_err(|error| go_dial_error(target, error))?;
            return Ok((connection, false));
        };
        let proxy_uri = proxy.uri();
        if proxy_uri.scheme_str().is_some_and(|scheme| scheme != "http") {
            bail!("net/http: proxy scheme {:?} is not supported", proxy_uri.scheme_str().unwrap_or(""));
        }
        let proxy_host = bare_host(proxy_uri.host().ok_or_else(|| anyhow!("net/http: proxy URL has no host"))?);
        let proxy_port = proxy_uri.port_u16().unwrap_or(80);
        let mut connection = (self.dial)(ctx, "tcp".to_string(), net_join_host_port(&proxy_host, &proxy_port.to_string())).await?;
        if https {
            proxy_tunnel(&mut connection, target, proxy.basic_auth()).await?;
        }
        Ok((connection, !https))
    }

    // The TLS handshake with the host name, bounded by the handshake timeout.
    async fn handshake(&self, host: &str, connection: Conn) -> Result<tokio_rustls::client::TlsStream<Conn>> {
        let name = rustls::pki_types::ServerName::try_from(host.to_string()).map_err(|error| anyhow!("tls: invalid server name {:?}: {}", host, error))?;
        let handshake = tokio_rustls::TlsConnector::from(self.tls.clone()).connect(name, connection);
        if self.tls_handshake_timeout.is_zero() {
            return handshake.await.map_err(go_tls_connect_error);
        }
        tokio::time::timeout(self.tls_handshake_timeout, handshake).await.map_err(|_| anyhow!("net/http: TLS handshake timeout"))?.map_err(go_tls_connect_error)
    }
}

// The host of a URL without the brackets of an IPv6 literal.
fn bare_host(host: &str) -> String {
    host.trim_start_matches('[').trim_end_matches(']').to_string()
}

// transportError - a failed round trip with the whole cause chain in its message (like Go's
// `Get "http://x": dial tcp 1.2.3.4:80: connect: connection refused`); an io::Error in the chain keeps its kind.
fn transport_error(error: hyper_util::client::legacy::Error, method: &http::Method, uri: &str) -> Error {
    // net/http: *url.Error{Op: "Get", URL: ..., Err: ...} reads `Get "https://host/path?query": cause`; a connect error
    // has no text of its own (the dial or TLS error is the cause).
    let own_text = if error.is_connect() { String::new() } else { error.to_string() };
    let causes: Vec<&(dyn std::error::Error + 'static)> = std::iter::successors(std::error::Error::source(&error), |cause| cause.source()).collect();
    let message = causes.iter().fold(own_text, |mut message, cause| {
        if !message.is_empty() {
            message.push_str(": ");
        }
        message.push_str(&cause.to_string());
        message
    });
    let kind = causes.iter().find_map(|cause| cause.downcast_ref::<std::io::Error>()).map(std::io::Error::kind);
    let method_name = method.as_str();
    let op = format!("{}{}", &method_name[..1], method_name[1..].to_ascii_lowercase());
    let message = format!("{} {:?}: {}", op, uri, message);
    match kind {
        Some(kind) => Error::new(std::io::Error::new(kind, message)),
        None => anyhow!(message),
    }
}

impl Transport {
    fn pool(&self) -> Result<Arc<PoolInner>> {
        let mut guard = self.pool.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(pool) = &*guard {
            return Ok(pool.clone());
        }
        let tls_cfg = self.tls_client_config.as_deref().cloned().unwrap_or_default();
        let proxy = if self.proxy_from_environment { Some(Arc::new(hyper_util::client::proxy::matcher::Matcher::from_env())) } else { None };
        let connector = TransportConnector(Arc::new(TransportConnSettings {
            // http.DefaultTransport dials with a 30s net.Dialer; a configured DialContext replaces it.
            dial: self.dial_context.clone().unwrap_or_else(|| dial_context_with_lookup_host(None, None)),
            tls: Arc::new(new_client_config(&tls_cfg, self.force_attempt_http2)?),
            tls_handshake_timeout: self.tls_handshake_timeout,
            proxy: proxy.clone(),
        }));
        let mut builder = hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new());
        builder.timer(hyper_util::rt::TokioTimer::new()).pool_timer(hyper_util::rt::TokioTimer::new());
        builder.pool_max_idle_per_host(if self.max_idle_conns_per_host > 0 { self.max_idle_conns_per_host as usize } else { 2 });
        builder.pool_idle_timeout(if self.idle_conn_timeout.is_zero() { None } else { Some(self.idle_conn_timeout) });
        if self.read_buffer_size >= 8192 {
            builder.http1_read_buf_exact_size(self.read_buffer_size);
        }
        let pool = Arc::new(PoolInner { client: builder.build(connector), proxy });
        *guard = Some(pool.clone());
        Ok(pool)
    }

    // send - RoundTrip on the pool. `sent` fires when the request body has been written; ResponseHeaderTimeout
    // counts from there (immediately when there is no signal).
    async fn send(&self, mut req: hyper::Request<ReqBody>, sent: Option<tokio::sync::oneshot::Receiver<()>>) -> Result<hyper::Response<hyper::body::Incoming>> {
        let pool = self.pool()?;
        // forward proxy for plain http: credentials travel in a header of the request itself
        if let Some(proxy_matcher) = &pool.proxy
            && req.uri().scheme_str() == Some("http") && !req.uri().host().map(is_loopback_host).unwrap_or(false)
                && let Some(authorization) = proxy_matcher.intercept(req.uri()).and_then(|i| i.basic_auth().cloned()) {
                    req.headers_mut().insert(http::header::PROXY_AUTHORIZATION, authorization);
                }
        let (method, uri) = (req.method().clone(), req.uri().to_string());
        let fut = pool.client.request(req);
        let rht = self.response_header_timeout;
        if rht.is_zero() {
            return fut.await.map_err(|error| transport_error(error, &method, &uri));
        }
        tokio::pin!(fut);
        let timeout = async move {
            if let Some(receiver) = sent {
                let _ = receiver.await;
            }
            tokio::time::sleep(rht).await
        };
        tokio::select! {
            result = &mut fut => result.map_err(|error| transport_error(error, &method, &uri)),
            _ = timeout => Err(anyhow!("net/http: timeout awaiting response headers")),
        }
    }
}

// ---- adapter between the RoundTripper traits (internal::http, rest::client) ----

// restAdapter lets an internal::http RoundTripper (globalInternodeTransport) be used by rest::NewClient.
pub struct RestAdapter(pub Arc<dyn RoundTripper>);

#[async_trait]
impl crate::internal::rest::RoundTripper for RestAdapter {
    async fn round_trip(&self, mut req: crate::internal::rest::HttpRequest) -> Result<crate::internal::rest::HttpResponse> {
        use std::io::Read;
        let mut builder = http::Request::builder().method(req.method.as_str()).uri(req.url.to_string());
        if let Some(headers) = builder.headers_mut() {
            *headers = req.header.clone();
        }
        // A reader of unknown length (no GetBody, no ContentLength: the netperf reader) is streamed.
        let streamed = req.body.is_some() && req.get_body.is_none() && req.content_length <= 0;
        let response = if streamed {
            self.0.round_trip_stream(builder.body(reader_body(req.body.take().unwrap()))?).await?
        } else {
            let mut data = Vec::new();
            if let Some(mut body) = req.body.take() {
                body.read_to_end(&mut data)?;
            }
            self.0.round_trip(builder.body(Bytes::from(data))?).await?
        };
        let (parts, data) = response.into_parts();
        Ok(crate::internal::rest::HttpResponse {
            status: parts.status.to_string(),
            status_code: parts.status.as_u16(),
            header: parts.headers,
            body: Box::new(crate::internal::rest::NopCloser(std::io::Cursor::new(data))),
        })
    }
}

// readerBody streams a blocking reader as a request body, 128 KiB per frame, until it returns EOF.
fn reader_body(reader: Box<dyn crate::internal::ioutil::IoReadCloser + Send>) -> ReqBody {
    let frames = futures::stream::unfold(reader, |mut reader| async move {
        use std::io::Read;
        let mut buffer = vec![0u8; 128 * 1024];
        match reader.read(&mut buffer) {
            Ok(0) => None,
            Ok(n) => {
                buffer.truncate(n);
                Some((Ok(hyper::body::Frame::data(Bytes::from(buffer))), reader))
            }
            Err(error) => Some((Err(error), reader)),
        }
    });
    http_body_util::StreamBody::new(frames).boxed_unsync()
}
