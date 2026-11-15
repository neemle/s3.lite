//! PORT OF go-src/internal/http/transports.go (203 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use async_trait::async_trait;
use tokio_util::sync::CancellationToken;
use crate::vendor::context;
use crate::vendor::crypto_tls as tls;
use futures::future::BoxFuture;
use futures::FutureExt;
use http_body_util::BodyExt as _;

// ---- stand-ins for Go's net/http client + crypto/tls types ----

// HttpRequest / HttpResponse - stand-ins for *http.Request / *http.Response
pub type HttpRequest = http::Request<Bytes>;
pub type HttpResponse = http::Response<Bytes>;

// x509.CertPool
pub type x509_CertPool = rustls::RootCertStore;

// tls.Config (only the fields used here); mapped onto rustls by tlsconf::NewClientConfig.
#[derive(Clone, Default)]
pub struct TlsConfig {
    pub RootCAs: Option<x509_CertPool>, // nil = system roots
    pub CipherSuites: Vec<u16>,         // only restricts TLS 1.0-1.2 suites, like Go
    pub ClientSessionCache: usize,      // tls.NewLRUClientSessionCache(capacity)
    pub InsecureSkipVerify: bool,
    // GetClientCertificate: certificate provider (certs.Manager.GetClientCertificate)
    pub GetClientCertificate: Option<GetClientCertificateFunc>,
}

// http.Transport (only the fields used here)
#[derive(Default)]
pub struct Transport {
    pub ProxyFromEnvironment: bool, // Proxy: http.ProxyFromEnvironment
    pub DialContext: Option<DialContext>,
    pub MaxIdleConnsPerHost: i32,
    pub WriteBufferSize: usize,
    pub ReadBufferSize: usize,
    pub IdleConnTimeout: Duration,
    pub ResponseHeaderTimeout: Duration,
    pub TLSHandshakeTimeout: Duration,
    pub TLSClientConfig: Option<Box<TlsConfig>>,
    pub ForceAttemptHTTP2: bool,
    pub DisableCompression: bool,
    // Rust-only: the connection pool (hyper client), built from the fields above on the first RoundTrip.
    pool: transportPool,
}

// A copy of a Transport is configured independently (Go copies the struct before `tr.Field = ..` tweaks), so it
// starts with its own, empty connection pool.
impl Clone for Transport {
    fn clone(&self) -> Self {
        Transport {
            ProxyFromEnvironment: self.ProxyFromEnvironment,
            DialContext: self.DialContext.clone(),
            MaxIdleConnsPerHost: self.MaxIdleConnsPerHost,
            WriteBufferSize: self.WriteBufferSize,
            ReadBufferSize: self.ReadBufferSize,
            IdleConnTimeout: self.IdleConnTimeout,
            ResponseHeaderTimeout: self.ResponseHeaderTimeout,
            TLSHandshakeTimeout: self.TLSHandshakeTimeout,
            TLSClientConfig: self.TLSClientConfig.clone(),
            ForceAttemptHTTP2: self.ForceAttemptHTTP2,
            DisableCompression: self.DisableCompression,
            pool: transportPool::default(),
        }
    }
}

// http.RoundTripper
#[async_trait]
pub trait RoundTripper: Send + Sync {
    async fn RoundTrip(&self, req: HttpRequest) -> Result<HttpResponse>;

    // RoundTripStream sends a request whose body is streamed, not buffered (a body of unknown length such as the
    // netperf reader never ends before the test is over). Transports that cannot stream collect the body first.
    async fn RoundTripStream(&self, req: http::Request<reqBody>) -> Result<HttpResponse> {
        let (parts, body) = req.into_parts();
        let data = body.collect().await?.to_bytes();
        self.RoundTrip(http::Request::from_parts(parts, data)).await
    }
}

#[async_trait]
impl RoundTripper for Transport {
    // net/http Transport.RoundTrip: the request body and the response body are fully buffered here because this
    // RoundTripper trait is defined over http::Request<Bytes> / http::Response<Bytes>; the streaming variant is the
    // vendor::net_http::RoundTripper impl below.
    async fn RoundTrip(&self, req: HttpRequest) -> Result<HttpResponse> {
        let (parts, body) = req.into_parts();
        let body: reqBody = http_body_util::Full::new(body).map_err(|never| match never {}).boxed_unsync();
        self.RoundTripStream(http::Request::from_parts(parts, body)).await
    }

    async fn RoundTripStream(&self, req: http::Request<reqBody>) -> Result<HttpResponse> {
        use http_body_util::BodyExt;
        let (mut parts, body) = req.into_parts();
        // Transport.DisableCompression == false: ask for gzip and transparently decode it (Go does the same unless
        // the caller set Accept-Encoding or Range itself).
        let mut gunzip = false;
        if !self.DisableCompression
            && parts.method != http::Method::HEAD
            && !parts.headers.contains_key(http::header::ACCEPT_ENCODING)
            && !parts.headers.contains_key(http::header::RANGE)
        {
            parts.headers.insert(http::header::ACCEPT_ENCODING, http::HeaderValue::from_static("gzip"));
            gunzip = true;
        }
        let (sent_tx, sent_rx) = tokio::sync::oneshot::channel::<()>();
        let body: reqBody = sentSignal::new(body, sent_tx).boxed_unsync();
        let hreq = hyper::Request::from_parts(parts, body);
        let resp = self.send(hreq, Some(sent_rx)).await?;
        let (mut parts, body) = resp.into_parts();
        let mut data = body.collect().await.map_err(|e| anyhow::Error::new(e).context("net/http: read response body"))?.to_bytes();
        if gunzip && parts.headers.get(http::header::CONTENT_ENCODING).map(|v| v.as_bytes().eq_ignore_ascii_case(b"gzip")).unwrap_or(false) {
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
pub static tlsClientSessionCacheSize: usize = 100;

// WriteBufferSize 64KiB moving up from 4KiB default
pub const WriteBufferSize: usize = 64 << 10;

// ReadBufferSize 64KiB moving up from 4KiB default
pub const ReadBufferSize: usize = 64 << 10;

// ConnSettings - contains connection settings.
#[derive(Clone, Default)]
pub struct ConnSettings {
    pub DialContext: Option<DialContext>, // Custom dialContext, DialTimeout is ignored if this is already setup.
    pub LookupHost: Option<LookupHost>,   // Custom lookupHost, is nil on containerized deployments.
    pub DialTimeout: Duration,

    // TLS Settings
    pub RootCAs: Option<x509_CertPool>,
    pub CipherSuites: Vec<u16>,

    // HTTP2
    pub EnableHTTP2: bool,

    // TCP Options
    pub TCPOptions: TCPOptions,
}

impl ConnSettings {
    pub fn getDefaultTransport(&self, mut maxIdleConnsPerHost: i32) -> Transport {
        if maxIdleConnsPerHost <= 0 {
            maxIdleConnsPerHost = 1024;
        }

        let mut dialContext = self.DialContext.clone();
        if dialContext.is_none() {
            dialContext = Some(DialContextWithLookupHost(
                self.LookupHost.clone(),
                Some(NewInternodeDialContext(self.DialTimeout, self.TCPOptions.clone())),
            ));
        }

        let tlsClientConfig = TlsConfig {
            RootCAs: self.RootCAs.clone(),
            CipherSuites: self.CipherSuites.clone(),
            ClientSessionCache: tlsClientSessionCacheSize,
            InsecureSkipVerify: false,
            GetClientCertificate: None,
        };

        // For more details about various values used here refer
        // https://golang.org/pkg/net/http/#Transport documentation
        let tr = Transport {
            ProxyFromEnvironment: true,
            DialContext: dialContext,
            MaxIdleConnsPerHost: maxIdleConnsPerHost,
            WriteBufferSize: WriteBufferSize,
            ReadBufferSize: ReadBufferSize,
            IdleConnTimeout: Duration::from_secs(15),
            ResponseHeaderTimeout: Duration::from_secs(15 * 60), // Conservative timeout is the default (for s3.lite internode)
            TLSHandshakeTimeout: Duration::from_secs(10),
            TLSClientConfig: Some(Box::new(tlsClientConfig)),
            ForceAttemptHTTP2: self.EnableHTTP2,
            // Go net/http automatically unzip if content-type is
            // gzip disable this feature, as we are always interested
            // in raw stream.
            DisableCompression: true,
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
    pub fn NewInternodeHTTPTransport(&self, maxIdleConnsPerHost: i32) -> Box<dyn Fn() -> Arc<dyn RoundTripper> + Send + Sync> {
        let mut tr = self.getDefaultTransport(maxIdleConnsPerHost);

        // Settings specific to internode requests.
        tr.TLSHandshakeTimeout = Duration::from_secs(15);

        let tr: Arc<Transport> = Arc::new(tr);
        Box::new(move || tr.clone() as Arc<dyn RoundTripper>)
    }

    // NewCustomHTTPProxyTransport is used only for proxied requests, specifically
    // only supports HTTP/1.1
    pub fn NewCustomHTTPProxyTransport(&self) -> Box<dyn Fn() -> Arc<Transport> + Send + Sync> {
        let mut s = self.clone();
        s.EnableHTTP2 = false;
        let mut tr = s.getDefaultTransport(0);

        // Settings specific to proxied requests.
        tr.ResponseHeaderTimeout = Duration::from_secs(30 * 60);

        let tr: Arc<Transport> = Arc::new(tr);
        Box::new(move || tr.clone())
    }

    // NewHTTPTransportWithTimeout allows setting a timeout for response headers
    pub fn NewHTTPTransportWithTimeout(&self, timeout: Duration) -> Transport {
        let mut tr = self.getDefaultTransport(0);

        // Settings specific to this transport.
        tr.ResponseHeaderTimeout = timeout;
        tr
    }

    // NewHTTPTransportWithClientCerts returns a new http configuration used for
    // communicating with client cert authentication.
    pub async fn NewHTTPTransportWithClientCerts(&self, ctx: CancellationToken, clientCert: &str, clientKey: &str) -> Result<Transport> {
        let mut transport = self.NewHTTPTransportWithTimeout(Duration::from_secs(60));
        if clientCert != "" && clientKey != "" {
            // tls.LoadX509KeyPair is config::LoadX509KeyPair here (it yields the TlsCertificate the manager serves).
            let c = crate::pkg::certs::NewManager(&context::Context::from(&ctx), clientCert, clientKey, crate::internal::config::LoadX509KeyPair)?;
            c.UpdateReloadDuration(Duration::from_secs(10));
            c.ReloadOnSignal(1); // allow reloads upon SIGHUP (syscall.SIGHUP == 1)
            transport.TLSClientConfig.as_mut().unwrap().GetClientCertificate = Some(Arc::new(move || c.GetClientCertificate()));
        }
        Ok(transport)
    }

    // NewRemoteTargetHTTPTransport returns a new http configuration
    // used while communicating with the remote replication targets.
    pub fn NewRemoteTargetHTTPTransport(&self, insecure: bool) -> Box<dyn Fn() -> Arc<Transport> + Send + Sync> {
        let mut tr = self.getDefaultTransport(0);

        tr.TLSHandshakeTimeout = Duration::from_secs(10);
        tr.ResponseHeaderTimeout = Duration::ZERO;
        tr.TLSClientConfig.as_mut().unwrap().InsecureSkipVerify = insecure;

        let tr: Arc<Transport> = Arc::new(tr);
        Box::new(move || tr.clone())
    }
}

// uaTransport - User-Agent  transport
pub struct uaTransport {
    pub ua: String,
    pub rt: Arc<dyn RoundTripper>,
}

#[async_trait]
impl RoundTripper for uaTransport {
    async fn RoundTrip(&self, req: HttpRequest) -> Result<HttpResponse> {
        let mut req2 = req.clone();
        req2.headers_mut().insert(http::header::USER_AGENT, http::HeaderValue::from_str(&self.ua)?);
        self.rt.RoundTrip(req2).await
    }

    async fn RoundTripStream(&self, mut req: http::Request<reqBody>) -> Result<HttpResponse> {
        req.headers_mut().insert(http::header::USER_AGENT, http::HeaderValue::from_str(&self.ua)?);
        self.rt.RoundTripStream(req).await
    }
}

// WithUserAgent wraps an existing transport with custom User-Agent
pub fn WithUserAgent(rt: Arc<dyn RoundTripper>, getUA: impl Fn() -> String) -> Arc<dyn RoundTripper> {
    Arc::new(uaTransport {
        ua: getUA(),
        rt,
    })
}

// The vendored net/http RoundTripper (what cmd code passes around as Arc<dyn http::RoundTripper>) for the
// internal transport, so that NewRemoteTargetHTTPTransport(..)() converts with http::RoundTripper_from. This is the
// streaming variant: the request body is streamed from `req.Body` and the response body is streamed to the caller.
#[async_trait]
impl crate::vendor::net_http::RoundTripper for Transport {
    async fn RoundTrip(&self, req: crate::vendor::net_http::Request) -> Result<crate::vendor::net_http::Response> {
        use futures::TryStreamExt;
        use http_body_util::BodyExt;
        use crate::vendor::net_http as nh;
        let mut headers = http::HeaderMap::new();
        for (k, vs) in req.Header.iter() {
            let name = match http::HeaderName::from_bytes(k.as_bytes()) {
                Ok(n) => n,
                Err(_) => continue,
            };
            for v in vs {
                if let Ok(val) = http::HeaderValue::from_str(v) {
                    headers.append(name.clone(), val);
                }
            }
        }
        if !req.Host.is_empty() && req.Host != req.URL.Host {
            if let Ok(v) = http::HeaderValue::from_str(&req.Host) {
                headers.insert(http::header::HOST, v);
            }
        }
        if req.Body.is_some() && req.ContentLength > 0 && !headers.contains_key(http::header::CONTENT_LENGTH) {
            // a known length avoids chunked transfer-encoding for the streamed body
            headers.insert(http::header::CONTENT_LENGTH, http::HeaderValue::from(req.ContentLength as u64));
        }
        // the body and the "request written" signal for ResponseHeaderTimeout
        let (sent_tx, sent_rx) = tokio::sync::oneshot::channel::<()>();
        let body: reqBody = if req.Body.is_some() {
            let stream = tokio_util::io::ReaderStream::new(req.Body.clone()).map_ok(hyper::body::Frame::data);
            sentSignal::new(http_body_util::StreamBody::new(stream).boxed_unsync(), sent_tx).boxed_unsync()
        } else {
            let _ = sent_tx.send(());
            http_body_util::Empty::<Bytes>::new().map_err(|never| match never {}).boxed_unsync()
        };
        let method = http::Method::from_bytes(req.Method.as_bytes())?;
        let mut hreq = hyper::Request::builder().method(method).uri(req.URL.String()).body(body)?;
        *hreq.headers_mut() = headers;
        let resp = self.send(hreq, Some(sent_rx)).await?;
        let (parts, body) = resp.into_parts();
        let code = parts.status.as_u16() as i32;
        let mut hdr = nh::Header::new();
        for (k, v) in parts.headers.iter() {
            hdr.Add(k.as_str(), String::from_utf8_lossy(v.as_bytes()).to_string());
        }
        let cl = parts.headers.get(http::header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<i64>().ok()).unwrap_or(-1);
        let (maj, min) = match parts.version {
            http::Version::HTTP_09 => (0, 9),
            http::Version::HTTP_10 => (1, 0),
            http::Version::HTTP_2 => (2, 0),
            http::Version::HTTP_3 => (3, 0),
            _ => (1, 1),
        };
        let stream = body.into_data_stream().map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e));
        Ok(nh::Response {
            Status: format!("{} {}", code, parts.status.canonical_reason().unwrap_or("")).trim_end().to_string(),
            StatusCode: code,
            Proto: format!("HTTP/{}.{}", maj, min),
            ProtoMajor: maj,
            ProtoMinor: min,
            Header: hdr,
            Body: nh::Body::from_async_reader(tokio_util::io::StreamReader::new(Box::pin(stream))),
            ContentLength: cl,
            Request: Some(Box::new(req)),
            ..Default::default()
        })
    }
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

pub type reqBody = http_body_util::combinators::UnsyncBoxBody<Bytes, std::io::Error>;
type hyperClient = hyper_util::client::legacy::Client<transportConnector, reqBody>;

struct poolInner {
    client: hyperClient,
    proxy: Option<Arc<hyper_util::client::proxy::matcher::Matcher>>,
}

#[derive(Default)]
struct transportPool(std::sync::Mutex<Option<Arc<poolInner>>>);

// sentSignal - reports when the request body has been fully handed to the connection (or failed).
struct sentSignal {
    inner: reqBody,
    tx: Option<tokio::sync::oneshot::Sender<()>>,
}

impl sentSignal {
    fn new(inner: reqBody, tx: tokio::sync::oneshot::Sender<()>) -> sentSignal {
        sentSignal { inner, tx: Some(tx) }
    }
}

impl hyper::body::Body for sentSignal {
    type Data = Bytes;
    type Error = std::io::Error;
    fn poll_frame(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<Option<std::result::Result<hyper::body::Frame<Bytes>, std::io::Error>>> {
        let this = &mut *self;
        let r = std::pin::Pin::new(&mut this.inner).poll_frame(cx);
        if let std::task::Poll::Ready(None) | std::task::Poll::Ready(Some(Err(_))) = &r {
            if let Some(tx) = this.tx.take() {
                let _ = tx.send(());
            }
        }
        r
    }
    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }
    fn size_hint(&self) -> hyper::body::SizeHint {
        self.inner.size_hint()
    }
}

impl Drop for sentSignal {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(());
        }
    }
}

// transportConn - a dialed (and TLS wrapped) connection with what the pool needs to know about it.
pub struct transportConn {
    io: hyper_util::rt::TokioIo<Conn>,
    viaProxy: bool,  // plain http through a forward proxy: absolute-form request line
    negotiatedH2: bool, // ALPN selected h2
}

impl hyper::rt::Read for transportConn {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: hyper::rt::ReadBufCursor<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.io).poll_read(cx, buf)
    }
}

impl hyper::rt::Write for transportConn {
    fn poll_write(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.io).poll_write(cx, buf)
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

impl Connection for transportConn {
    fn connected(&self) -> Connected {
        let mut c = Connected::new();
        if self.viaProxy {
            c = c.proxy(true);
        }
        if self.negotiatedH2 {
            c = c.negotiated_h2();
        }
        c
    }
}

struct connSettings {
    dial: DialContext,
    tls: Arc<rustls::ClientConfig>,
    tlsHandshakeTimeout: Duration,
    proxy: Option<Arc<hyper_util::client::proxy::matcher::Matcher>>,
}

#[derive(Clone)]
pub struct transportConnector(Arc<connSettings>);

impl tower::Service<http::Uri> for transportConnector {
    type Response = transportConn;
    type Error = Error;
    type Future = BoxFuture<'static, Result<transportConn>>;

    fn poll_ready(&mut self, _: &mut std::task::Context<'_>) -> std::task::Poll<std::result::Result<(), Error>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn call(&mut self, uri: http::Uri) -> Self::Future {
        let s = self.0.clone();
        async move { s.connect(uri).await }.boxed()
    }
}

fn isLoopbackHost(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host.trim_start_matches('[').trim_end_matches(']').parse::<std::net::IpAddr>().map(|ip| ip.is_loopback()).unwrap_or(false)
}

// proxyTunnel - HTTP CONNECT through a forward proxy (`c` is the connection to the proxy).
async fn proxyTunnel(c: &mut Conn, target: &str, auth: Option<&http::HeaderValue>) -> Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut req = format!("CONNECT {t} HTTP/1.1\r\nHost: {t}\r\n", t = target);
    if let Some(a) = auth {
        req.push_str(&format!("Proxy-Authorization: {}\r\n", a.to_str()?));
    }
    req.push_str("\r\n");
    c.write_all(req.as_bytes()).await?;
    c.flush().await?;
    let mut head: Vec<u8> = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > 16 << 10 {
            bail!("net/http: proxy CONNECT response too large");
        }
        if c.read(&mut b).await? == 0 {
            bail!("net/http: unexpected EOF reading proxy CONNECT response");
        }
        head.push(b[0]);
    }
    let line = String::from_utf8_lossy(head.split(|&x| x == b'\n').next().unwrap_or_default()).trim().to_string();
    if line.split_whitespace().nth(1) != Some("200") {
        bail!("net/http: proxy CONNECT to {} failed: {}", target, line);
    }
    Ok(())
}

impl connSettings {
    async fn connect(&self, uri: http::Uri) -> Result<transportConn> {
        let https = match uri.scheme_str() {
            Some("https") => true,
            Some("http") => false,
            other => bail!("net/http: unsupported protocol scheme {:?}", other.unwrap_or("")),
        };
        let host = uri.host().ok_or_else(|| anyhow!("net/http: no Host in request URL"))?.trim_start_matches('[').trim_end_matches(']').to_string();
        let port = uri.port_u16().unwrap_or(if https { 443 } else { 80 });
        let target = net_JoinHostPort(&host, &port.to_string());
        let proxy = if isLoopbackHost(&host) { None } else { self.proxy.as_ref().and_then(|m| m.intercept(&uri)) };
        let ctx = CancellationToken::new();
        let mut viaProxy = false;
        let mut negotiatedH2 = false;

        let mut conn: Conn = match &proxy {
            None => (self.dial)(ctx, "tcp".to_string(), target.clone()).await.map_err(|e| goDialError(&target, e))?,
            Some(px) => {
                let pu = px.uri();
                if pu.scheme_str().map(|s| s != "http").unwrap_or(false) {
                    bail!("net/http: proxy scheme {:?} is not supported", pu.scheme_str().unwrap_or(""));
                }
                let phost = pu.host().ok_or_else(|| anyhow!("net/http: proxy URL has no host"))?.trim_start_matches('[').trim_end_matches(']').to_string();
                let pport = pu.port_u16().unwrap_or(80);
                let mut c = (self.dial)(ctx, "tcp".to_string(), net_JoinHostPort(&phost, &pport.to_string())).await?;
                if https {
                    proxyTunnel(&mut c, &target, px.basic_auth()).await?;
                } else {
                    viaProxy = true;
                }
                c
            }
        };

        if https {
            let name = rustls::pki_types::ServerName::try_from(host.clone()).map_err(|e| anyhow!("tls: invalid server name {:?}: {}", host, e))?;
            let hs = tokio_rustls::TlsConnector::from(self.tls.clone()).connect(name, conn);
            let stream = if self.tlsHandshakeTimeout.is_zero() {
                hs.await.map_err(goTlsConnectError)?
            } else {
                tokio::time::timeout(self.tlsHandshakeTimeout, hs).await.map_err(|_| anyhow!("net/http: TLS handshake timeout"))?.map_err(goTlsConnectError)?
            };
            if stream.get_ref().1.alpn_protocol() == Some(b"h2".as_slice()) {
                negotiatedH2 = true;
            }
            conn = Box::new(stream);
        }
        Ok(transportConn { io: hyper_util::rt::TokioIo::new(conn), viaProxy, negotiatedH2 })
    }
}

// transportError - a failed round trip with the whole cause chain in its message (like Go's
// `Get "http://x": dial tcp 1.2.3.4:80: connect: connection refused`); an io::Error in the chain keeps its kind.
fn transportError(e: hyper_util::client::legacy::Error, method: &http::Method, uri: &str) -> Error {
    // net/http: *url.Error{Op: "Get", URL: ..., Err: ...} reads `Get "https://host/path?query": cause`; a connect error
    // has no text of its own (the dial or TLS error is the cause).
    let mut msg = if e.is_connect() { String::new() } else { e.to_string() };
    let mut kind: Option<std::io::ErrorKind> = None;
    let mut cur: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(&e);
    while let Some(c) = cur {
        if !msg.is_empty() {
            msg.push_str(": ");
        }
        msg.push_str(&c.to_string());
        if kind.is_none() {
            kind = c.downcast_ref::<std::io::Error>().map(|i| i.kind());
        }
        cur = c.source();
    }
    let m = method.as_str();
    let op = format!("{}{}", &m[..1], m[1..].to_ascii_lowercase());
    let msg = format!("{} {:?}: {}", op, uri, msg);
    match kind {
        Some(k) => Error::new(std::io::Error::new(k, msg)),
        None => anyhow!(msg),
    }
}

impl Transport {
    fn pool(&self) -> Result<Arc<poolInner>> {
        let mut g = self.pool.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = &*g {
            return Ok(p.clone());
        }
        let tlsCfg = self.TLSClientConfig.as_deref().cloned().unwrap_or_default();
        let proxy = if self.ProxyFromEnvironment { Some(Arc::new(hyper_util::client::proxy::matcher::Matcher::from_env())) } else { None };
        let connector = transportConnector(Arc::new(connSettings {
            // http.DefaultTransport dials with a 30s net.Dialer; a configured DialContext replaces it.
            dial: self.DialContext.clone().unwrap_or_else(|| DialContextWithLookupHost(None, None)),
            tls: Arc::new(NewClientConfig(&tlsCfg, self.ForceAttemptHTTP2)?),
            tlsHandshakeTimeout: self.TLSHandshakeTimeout,
            proxy: proxy.clone(),
        }));
        let mut b = hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new());
        b.timer(hyper_util::rt::TokioTimer::new()).pool_timer(hyper_util::rt::TokioTimer::new());
        b.pool_max_idle_per_host(if self.MaxIdleConnsPerHost > 0 { self.MaxIdleConnsPerHost as usize } else { 2 });
        b.pool_idle_timeout(if self.IdleConnTimeout.is_zero() { None } else { Some(self.IdleConnTimeout) });
        if self.ReadBufferSize >= 8192 {
            b.http1_read_buf_exact_size(self.ReadBufferSize);
        }
        let p = Arc::new(poolInner { client: b.build(connector), proxy });
        *g = Some(p.clone());
        Ok(p)
    }

    // send - RoundTrip on the pool. `sent` fires when the request body has been written; ResponseHeaderTimeout
    // counts from there (immediately when there is no signal).
    async fn send(&self, mut req: hyper::Request<reqBody>, sent: Option<tokio::sync::oneshot::Receiver<()>>) -> Result<hyper::Response<hyper::body::Incoming>> {
        let pool = self.pool()?;
        // forward proxy for plain http: credentials travel in a header of the request itself
        if let Some(m) = &pool.proxy {
            if req.uri().scheme_str() == Some("http") && !req.uri().host().map(isLoopbackHost).unwrap_or(false) {
                if let Some(a) = m.intercept(req.uri()).and_then(|i| i.basic_auth().cloned()) {
                    req.headers_mut().insert(http::header::PROXY_AUTHORIZATION, a);
                }
            }
        }
        let (method, uri) = (req.method().clone(), req.uri().to_string());
        let fut = pool.client.request(req);
        let rht = self.ResponseHeaderTimeout;
        if rht.is_zero() {
            return fut.await.map_err(|e| transportError(e, &method, &uri));
        }
        tokio::pin!(fut);
        let timeout = async move {
            if let Some(rx) = sent {
                let _ = rx.await;
            }
            tokio::time::sleep(rht).await
        };
        tokio::select! {
            r = &mut fut => r.map_err(|e| transportError(e, &method, &uri)),
            _ = timeout => Err(anyhow!("net/http: timeout awaiting response headers")),
        }
    }
}

// ---- adapters between the three RoundTripper traits (internal::http, rest::client, vendor::net_http) ----

// restAdapter lets an internal::http RoundTripper (globalInternodeTransport) be used by rest::NewClient.
pub struct restAdapter(pub Arc<dyn RoundTripper>);

#[async_trait]
impl crate::internal::rest::RoundTripper for restAdapter {
    async fn RoundTrip(&self, mut req: crate::internal::rest::HttpRequest) -> Result<crate::internal::rest::HttpResponse> {
        use std::io::Read;
        let mut builder = http::Request::builder().method(req.Method.as_str()).uri(req.URL.to_string());
        if let Some(h) = builder.headers_mut() {
            *h = req.Header.clone();
        }
        // A reader of unknown length (no GetBody, no ContentLength: the netperf reader) is streamed.
        let streamed = req.Body.is_some() && req.GetBody.is_none() && req.ContentLength <= 0;
        let resp = if streamed {
            self.0.RoundTripStream(builder.body(readerBody(req.Body.take().unwrap()))?).await?
        } else {
            let mut data = Vec::new();
            if let Some(mut b) = req.Body.take() {
                b.read_to_end(&mut data)?;
            }
            self.0.RoundTrip(builder.body(Bytes::from(data))?).await?
        };
        let (parts, data) = resp.into_parts();
        Ok(crate::internal::rest::HttpResponse {
            Status: parts.status.to_string(),
            StatusCode: parts.status.as_u16(),
            Header: parts.headers,
            Body: Box::new(crate::internal::rest::NopCloser(std::io::Cursor::new(data))),
        })
    }
}

// readerBody streams a blocking reader as a request body, 128 KiB per frame, until it returns EOF.
fn readerBody(r: Box<dyn crate::internal::ioutil::IoReadCloser + Send>) -> reqBody {
    let frames = futures::stream::unfold(r, |mut r| async move {
        use std::io::Read;
        let mut buf = vec![0u8; 128 * 1024];
        match r.read(&mut buf) {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((Ok(hyper::body::Frame::data(Bytes::from(buf))), r))
            }
            Err(e) => Some((Err(e), r)),
        }
    });
    http_body_util::StreamBody::new(frames).boxed_unsync()
}

// netHttpAdapter lets an internal::http RoundTripper be used as a vendor::net_http RoundTripper.
pub struct netHttpAdapter(pub Arc<dyn RoundTripper>);

#[async_trait]
impl crate::vendor::net_http::RoundTripper for netHttpAdapter {
    async fn RoundTrip(&self, req: crate::vendor::net_http::Request) -> Result<crate::vendor::net_http::Response> {
        use tokio::io::AsyncReadExt;
        let mut data = Vec::new();
        if req.Body.is_some() {
            let mut b = req.Body.clone();
            b.read_to_end(&mut data).await?;
        }
        let mut builder = http::Request::builder().method(req.Method.as_str()).uri(req.URL.String());
        for (k, vs) in req.Header.iter() {
            for v in vs {
                builder = builder.header(k.as_str(), v.as_str());
            }
        }
        let resp = self.0.RoundTrip(builder.body(Bytes::from(data))?).await?;
        let (parts, data) = resp.into_parts();
        let mut hdr = crate::vendor::net_http::Header::new();
        for (k, v) in parts.headers.iter() {
            hdr.Add(k.as_str(), String::from_utf8_lossy(v.as_bytes()).to_string());
        }
        let code = parts.status.as_u16() as i32;
        Ok(crate::vendor::net_http::Response {
            Status: format!("{} {}", code, parts.status.canonical_reason().unwrap_or("")).trim_end().to_string(),
            StatusCode: code,
            Proto: "HTTP/1.1".to_string(),
            ProtoMajor: 1,
            ProtoMinor: 1,
            Header: hdr,
            ContentLength: data.len() as i64,
            Body: crate::vendor::net_http::Body::from_bytes(data.to_vec()),
            Request: Some(Box::new(req)),
            ..Default::default()
        })
    }
}

/// Adapter into the Go `net/http` RoundTripper of the gostd crate (the `IntoRoundTripper` impls for these two types
/// cannot live here: trait and `Arc<dyn RoundTripper>` are both foreign to either crate).
pub trait IntoNetRoundTripper {
    fn into_round_tripper(self) -> Arc<dyn crate::vendor::net_http::RoundTripper>;
}

impl IntoNetRoundTripper for Arc<dyn RoundTripper> {
    fn into_round_tripper(self) -> Arc<dyn crate::vendor::net_http::RoundTripper> {
        Arc::new(netHttpAdapter(self))
    }
}

impl IntoNetRoundTripper for Option<Arc<dyn RoundTripper>> {
    fn into_round_tripper(self) -> Arc<dyn crate::vendor::net_http::RoundTripper> {
        match self {
            Some(t) => Arc::new(netHttpAdapter(t)),
            None => crate::vendor::net_http::DefaultTransport.clone() as Arc<dyn crate::vendor::net_http::RoundTripper>,
        }
    }
}
