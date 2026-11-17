//! PORT OF go-src/internal/handlers/forwarder.go (234 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::sync::LazyLock;

use crate::internal::bpool;

pub const defaultFlushInterval: Duration = Duration::from_millis(100);

// http.ResponseWriter-ish error handler: (w, r, err) -> response
pub type ForwarderErrorHandler = Arc<dyn Fn(&http::Request<Bytes>, Error) -> http::Response<Bytes> + Send + Sync>;

// Forwarder forwards all incoming HTTP requests to configured transport.
pub struct Forwarder {
    // http.RoundTripper -> reqwest::Client (None == nil)
    pub RoundTripper: Option<reqwest::Client>,
    pub PassHost: bool,
    pub Logger: Option<Arc<dyn Fn(&Error) + Send + Sync>>,
    pub ErrorHandler: Option<ForwarderErrorHandler>,

    // internal variables
    pub rewriter: Option<headerRewriter>,
}

impl Default for Forwarder {
    fn default() -> Self {
        Forwarder { RoundTripper: None, PassHost: false, Logger: None, ErrorHandler: None, rewriter: None }
    }
}

// NewForwarder creates an instance of Forwarder based on the provided list of configuration options
pub fn NewForwarder(mut f: Forwarder) -> Forwarder {
    f.rewriter = Some(headerRewriter {});
    if f.RoundTripper.is_none() {
        f.RoundTripper = Some(reqwest::Client::new()); // http.DefaultTransport
    }

    f
}

// httputil.BufferPool
pub trait BufferPool: Send + Sync {
    fn Get(&self) -> Vec<u8>;
    fn Put(&self, buf: Vec<u8>);
}

pub struct bufPool {
    pub sz: usize,
    pub pool: bpool::Pool<Option<Box<Vec<u8>>>>, // bpool.Pool[*[]byte]
}

impl bufPool {
    pub fn Put(&self, buf: Vec<u8>) {
        if buf.capacity() < self.sz || buf.capacity() > self.sz * 2 {
            // Buffer too small or will likely leak memory after being expanded.
            // Drop it.
            return;
        }
        self.pool.Put(Some(Box::new(buf)));
    }

    pub fn Get(&self) -> Vec<u8> {
        let bufp = self.pool.Get();
        match bufp {
            None => Vec::with_capacity(self.sz),
            Some(mut b) => {
                if b.capacity() < self.sz {
                    return Vec::with_capacity(self.sz);
                }
                b.resize(self.sz, 0); // (*bufp)[:b.sz]
                *b
            }
        }
    }
}

impl BufferPool for bufPool {
    fn Get(&self) -> Vec<u8> {
        bufPool::Get(self)
    }
    fn Put(&self, buf: Vec<u8>) {
        bufPool::Put(self, buf)
    }
}

pub fn newBufPool(sz: usize) -> Arc<dyn BufferPool> {
    Arc::new(bufPool {
        sz: sz,
        pool: bpool::Pool { New: Some(Box::new(move || {
            let buf = vec![0u8; sz];
            Some(Box::new(buf))
        })), ..Default::default() },
    })
}

impl Forwarder {
    // ServeHTTP forwards HTTP traffic using the configured transport
    pub async fn ServeHTTP(&self, inReq: http::Request<Bytes>) -> http::Response<Bytes> {
        // outReq := new(http.Request); *outReq = *inReq
        let mut outReq = http::Request::new(inReq.body().clone());
        *outReq.method_mut() = inReq.method().clone();
        *outReq.uri_mut() = inReq.uri().clone();
        *outReq.version_mut() = inReq.version();
        *outReq.headers_mut() = inReq.headers().clone(); // includes shallow copies of maps, but we handle this in Director
        *outReq.extensions_mut() = inReq.extensions().clone();

        // TODO(port): httputil.ReverseProxy{Director, BufferPool: newBufPool(128 << 10), Transport: f.RoundTripper,
        //   FlushInterval: defaultFlushInterval, ErrorHandler: f.customErrHandler}. Streaming/flush not ported; body buffered.
        let _bufferPool = newBufPool(128 << 10);
        let inURL = inReq.uri().clone();
        // Director: f.modifyRequest(req, inReq.URL)
        self.modifyRequest(&mut outReq, &inURL);

        let transport = self.RoundTripper.as_ref().unwrap();
        let method = outReq.method().clone();
        let url = outReq.uri().to_string();
        let res = transport
            .request(method, url)
            .headers(outReq.headers().clone())
            .body(outReq.body().clone())
            .send()
            .await;
        match res {
            Ok(resp) => {
                let mut b = http::Response::builder().status(resp.status());
                for (k, v) in resp.headers().iter() {
                    b = b.header(k, v);
                }
                let body = resp.bytes().await.unwrap_or_default();
                b.body(body).unwrap()
            }
            Err(err) => {
                let err = Error::from(err);
                if let Some(eh) = &self.ErrorHandler {
                    eh(&inReq, err)
                } else {
                    self.customErrHandler(&inReq, err)
                }
            }
        }
    }

    // customErrHandler is originally implemented to avoid having the following error
    //
    //	`http: proxy error: context canceled` printed by Golang
    pub fn customErrHandler(&self, r: &http::Request<Bytes>, err: Error) -> http::Response<Bytes> {
        // TODO(port): `err != context.Canceled` comparison
        if let Some(Logger) = &self.Logger
            && err.to_string() != "context canceled" {
                Logger(&err);
            }
        http::Response::builder().status(http::StatusCode::BAD_GATEWAY).body(Bytes::new()).unwrap()
    }

    pub fn getURLFromRequest(&self, req: &http::Request<Bytes>) -> http::Uri {
        // If the Request was created by Go via a real HTTP request,  RequestURI will
        // contain the original query string. If the Request was created in code, RequestURI
        // will be empty, and we will use the URL object instead
        // TODO(port): RequestURI vs URL distinction: http::Request has a single uri().
        
        req.uri().clone()
    }

    // Modify the request to handle the target URL
    pub fn modifyRequest(&self, outReq: &mut http::Request<Bytes>, target: &http::Uri) {
        // outReq.URL = copyURL(outReq.URL)
        let outURL = copyURL(outReq.uri());
        let mut parts = outURL.into_parts();
        parts.scheme = target.scheme().cloned();
        parts.authority = target.authority().cloned();

        let u = self.getURLFromRequest(outReq);

        // outReq.URL.Path = u.Path; RawPath = u.RawPath; RawQuery = u.RawQuery
        parts.path_and_query = u.path_and_query().cloned();
        // outReq.RequestURI = "" // Outgoing request should not have RequestURI
        if let Ok(uri) = http::Uri::from_parts(parts) {
            *outReq.uri_mut() = uri;
        }

        // Do not pass client Host header unless requested.
        if !self.PassHost {
            // outReq.Host = target.Host
            if let Some(a) = target.authority()
                && let Ok(v) = http::HeaderValue::from_str(a.as_str()) {
                    outReq.headers_mut().insert(http::header::HOST, v);
                }
        }

        // TODO: only supports HTTP 1.1 for now.
        *outReq.version_mut() = http::Version::HTTP_11;

        self.rewriter.as_ref().unwrap().Rewrite(outReq);

        // Disable closeNotify when method GET for http pipelining
        if outReq.method() == http::Method::GET {
            // quietReq := outReq.WithContext(context.Background())
            // TODO(port): no request-context in http::Request
        }
    }
}

// copyURL provides update safe copy by avoiding shallow copying User field
pub fn copyURL(i: &http::Uri) -> http::Uri {
    i.clone()
}

// headerRewriter is responsible for removing hop-by-hop headers and setting forwarding headers
#[derive(Clone, Copy, Default)]
pub struct headerRewriter {}

// Clean up IP in case if it is ipv6 address and it has {zone} information in it, like
// "[fe80::d806:a55d:eb1b:49cc%vEthernet (vmxnet3 Ethernet Adapter - Virtual Switch)]:64692"
pub fn ipv6fix(clientIP: &str) -> String {
    clientIP.split('%').next().unwrap_or("").to_string()
}

// peerOf - the peer address, the TLS flag and the host of an http::Request, as the extensions the server layer sets
// (RemoteAddr, TlsInfo) and the request target carry them.
fn peerOf(req: &http::Request<Bytes>) -> (String, bool, String) {
    let remote = req.extensions().get::<RemoteAddr>().map(|ra| ra.0.clone()).unwrap_or_default();
    let host = req.uri().authority().map(std::string::ToString::to_string).unwrap_or_default();
    (remote, req.extensions().get::<TlsInfo>().is_some(), host)
}

fn viewOf<'a>(req: &'a http::Request<Bytes>, peer: &'a (String, bool, String)) -> SourceReq<'a> {
    SourceReq { headers: req.headers(), remote: &peer.0, tls: peer.1, host: &peer.2 }
}

// setIfEmpty sets a forwarding header the request does not carry yet (or carries empty).
fn setIfEmpty(h: &mut http::HeaderMap, k: &'static str, v: &str) {
    if h.get(k).is_none_or(|old| old.is_empty())
        && let Ok(v) = http::HeaderValue::from_str(v)
    {
        h.insert(k, v);
    }
}

impl headerRewriter {
    pub fn Rewrite(&self, req: &mut http::Request<Bytes>) {
        let peer = peerOf(req);
        // Forwarding this request attaches the node's own identity to it, so anything
        // the peer was not entitled to claim has to go first. X-Forwarded-For needs no
        // such handling: the reverse proxy appends the peer we actually saw, and the
        // receiving node reaches that entry before any the client injected to its
        // left. X-Real-IP and RFC 7239 Forwarded carry no chain, so a client's copy
        // would otherwise arrive at the next node vouched for by this one.
        if !TrustsForwardedHeaders(&viewOf(req, &peer)) {
            req.headers_mut().remove(xRealIP);
            req.headers_mut().remove(forwarded);
        }

        if let Some((clientIP, _)) = net_SplitHostPort(&peer.0) {
            setIfEmpty(req.headers_mut(), xRealIP, &ipv6fix(&clientIP));
        }
        setIfEmpty(req.headers_mut(), xForwardedProto, if peer.1 { "https" } else { "http" });
        let port = forwardedPortOf(&viewOf(req, &peer));
        setIfEmpty(req.headers_mut(), xForwardedPort, &port);
        let host = reqHost(&viewOf(req, &peer));
        if host != "" {
            setIfEmpty(req.headers_mut(), xForwardedHost, &host);
        }
    }
}

pub fn forwardedPort(req: Option<&http::Request<Bytes>>) -> String {
    match req {
        None => String::new(),
        Some(r) => forwardedPortOf(&viewOf(r, &peerOf(r))),
    }
}

fn forwardedPortOf(req: &SourceReq<'_>) -> String {
    if let Some((_, port)) = net_SplitHostPort(&reqHost(req))
        && port != "" {
            return port;
        }

    if hasTLS(req) {
        return "443".to_string();
    }

    "80".to_string()
}
