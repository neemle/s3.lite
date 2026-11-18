//! PORT OF go-src/internal/handlers/forwarder.go (234 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;


use crate::internal::bpool;

// http.ResponseWriter-ish error handler: (w, r, err) -> response
pub type ForwarderErrorHandler = Arc<dyn Fn(&http::Request<Bytes>, Error) -> http::Response<Bytes> + Send + Sync>;

// Forwarder forwards all incoming HTTP requests to configured transport.
pub struct Forwarder {
    // http.RoundTripper -> reqwest::Client (None == nil)
    pub round_tripper: Option<reqwest::Client>,
    pub pass_host: bool,
    pub logger: Option<Arc<dyn Fn(&Error) + Send + Sync>>,
    pub error_handler: Option<ForwarderErrorHandler>,

    // which peers may tell the forwarder where a request came from (what it relays and what it overwrites)
    pub source_trust: Arc<SourceTrust>,

    // internal variables
    pub rewriter: Option<HeaderRewriter>,
}

impl Default for Forwarder {
    fn default() -> Self {
        Forwarder { round_tripper: None, pass_host: false, logger: None, error_handler: None, source_trust: Arc::default(), rewriter: None }
    }
}

// NewForwarder creates an instance of Forwarder based on the provided list of configuration options
pub fn new_forwarder(mut forwarder: Forwarder) -> Forwarder {
    forwarder.rewriter = Some(HeaderRewriter { trust: forwarder.source_trust.clone() });
    if forwarder.round_tripper.is_none() {
        forwarder.round_tripper = Some(reqwest::Client::new()); // http.DefaultTransport
    }

    forwarder
}

// httputil.BufferPool
pub trait BufferPool: Send + Sync {
    fn get_value(&self) -> Vec<u8>;
    fn put(&self, buffer: Vec<u8>);
}

pub struct BufPool {
    pub sz: usize,
    pub pool: bpool::Pool<Option<Box<Vec<u8>>>>, // bpool.Pool[*[]byte]
}

impl BufPool {
    pub fn put(&self, buffer: Vec<u8>) {
        if buffer.capacity() < self.sz || buffer.capacity() > self.sz * 2 {
            // Buffer too small or will likely leak memory after being expanded.
            // Drop it.
            return;
        }
        self.pool.put(Some(Box::new(buffer)));
    }

    pub fn get_value(&self) -> Vec<u8> {
        let bufp = self.pool.get_value();
        match bufp {
            None => Vec::with_capacity(self.sz),
            Some(mut buffer) => {
                if buffer.capacity() < self.sz {
                    return Vec::with_capacity(self.sz);
                }
                buffer.resize(self.sz, 0); // (*bufp)[:b.sz]
                *buffer
            }
        }
    }
}

impl BufferPool for BufPool {
    fn get_value(&self) -> Vec<u8> {
        BufPool::get_value(self)
    }
    fn put(&self, buffer: Vec<u8>) {
        BufPool::put(self, buffer)
    }
}

pub fn new_buf_pool(size: usize) -> Arc<dyn BufferPool> {
    Arc::new(BufPool {
        sz: size,
        pool: bpool::Pool { new: Some(Box::new(move || {
            let buffer = vec![0u8; size];
            Some(Box::new(buffer))
        })), ..Default::default() },
    })
}

impl Forwarder {
    // ServeHTTP forwards HTTP traffic using the configured transport
    pub async fn serve_http(&self, in_req: http::Request<Bytes>) -> http::Response<Bytes> {
        let out_req = self.outgoing_request(&in_req);
        let transport = self.round_tripper.as_ref().unwrap();
        let result = transport
            .request(out_req.method().clone(), out_req.uri().to_string())
            .headers(out_req.headers().clone())
            .body(out_req.body().clone())
            .send()
            .await;
        match result {
            Ok(response) => relayed(response).await,
            Err(error) => {
                let error = Error::from(error);
                match &self.error_handler {
                    Some(handler) => handler(&in_req, error),
                    None => self.custom_err_handler(&in_req, error),
                }
            }
        }
    }

    // The request sent upstream: a copy of the incoming one aimed at the incoming target, with the forwarding headers rewritten.
    fn outgoing_request(&self, in_req: &http::Request<Bytes>) -> http::Request<Bytes> {
        // outReq := new(http.Request); *outReq = *inReq
        let mut out_req = http::Request::new(in_req.body().clone());
        *out_req.method_mut() = in_req.method().clone();
        *out_req.uri_mut() = in_req.uri().clone();
        *out_req.version_mut() = in_req.version();
        *out_req.headers_mut() = in_req.headers().clone(); // includes shallow copies of maps, but we handle this in Director
        *out_req.extensions_mut() = in_req.extensions().clone();

        // TODO(port): httputil.ReverseProxy{Director, BufferPool: newBufPool(128 << 10), Transport: f.RoundTripper,
        //   FlushInterval: defaultFlushInterval, ErrorHandler: f.customErrHandler}. Streaming/flush not ported; body buffered.
        // Director: f.modifyRequest(req, inReq.URL)
        self.modify_request(&mut out_req, in_req.uri());
        out_req
    }

    // customErrHandler is originally implemented to avoid having the following error
    //
    //	`http: proxy error: context canceled` printed by Golang
    pub(crate) fn custom_err_handler(&self, _r: &http::Request<Bytes>, err: Error) -> http::Response<Bytes> {
        // TODO(port): `err != context.Canceled` comparison
        if let Some(logger) = &self.logger
            && err.to_string() != "context canceled" {
                logger(&err);
            }
        http::Response::builder().status(http::StatusCode::BAD_GATEWAY).body(Bytes::new()).unwrap()
    }

    pub(crate) fn get_url_from_request(&self, req: &http::Request<Bytes>) -> http::Uri {
        // If the Request was created by Go via a real HTTP request,  RequestURI will
        // contain the original query string. If the Request was created in code, RequestURI
        // will be empty, and we will use the URL object instead
        // TODO(port): RequestURI vs URL distinction: http::Request has a single uri().
        
        req.uri().clone()
    }

    // Modify the request to handle the target URL
    pub(crate) fn modify_request(&self, out_req: &mut http::Request<Bytes>, target: &http::Uri) {
        // outReq.URL = copyURL(outReq.URL)
        let out_url = copy_url(out_req.uri());
        let mut parts = out_url.into_parts();
        parts.scheme = target.scheme().cloned();
        parts.authority = target.authority().cloned();

        let url = self.get_url_from_request(out_req);

        // outReq.URL.Path = u.Path; RawPath = u.RawPath; RawQuery = u.RawQuery
        parts.path_and_query = url.path_and_query().cloned();
        // outReq.RequestURI = "" // Outgoing request should not have RequestURI
        if let Ok(uri) = http::Uri::from_parts(parts) {
            *out_req.uri_mut() = uri;
        }

        // Do not pass client Host header unless requested.
        if !self.pass_host {
            // outReq.Host = target.Host
            if let Some(authority) = target.authority()
                && let Ok(header_value) = http::HeaderValue::from_str(authority.as_str()) {
                    out_req.headers_mut().insert(http::header::HOST, header_value);
                }
        }

        // TODO: only supports HTTP 1.1 for now.
        *out_req.version_mut() = http::Version::HTTP_11;

        self.rewriter.as_ref().unwrap().rewrite(out_req);

        // Disable closeNotify when method GET for http pipelining
        if out_req.method() == http::Method::GET {
            // quietReq := outReq.WithContext(context.Background())
            // TODO(port): no request-context in http::Request
        }
    }
}

// The upstream answer as the response of the forwarder (buffered).
async fn relayed(response: reqwest::Response) -> http::Response<Bytes> {
    let mut builder = http::Response::builder().status(response.status());
    for (name, header_value) in response.headers().iter() {
        builder = builder.header(name, header_value);
    }
    let body = response.bytes().await.unwrap_or_default();
    builder.body(body).unwrap()
}

// copyURL provides update safe copy by avoiding shallow copying User field
pub(crate) fn copy_url(i: &http::Uri) -> http::Uri {
    i.clone()
}

// headerRewriter is responsible for removing hop-by-hop headers and setting forwarding headers
#[derive(Clone)]
pub struct HeaderRewriter {
    trust: Arc<SourceTrust>,
}

// Clean up IP in case if it is ipv6 address and it has {zone} information in it, like
// "[fe80::d806:a55d:eb1b:49cc%vEthernet (vmxnet3 Ethernet Adapter - Virtual Switch)]:64692"
pub fn ipv6fix(client_ip: &str) -> String {
    client_ip.split('%').next().unwrap_or("").to_string()
}

// peerOf - the peer address, the TLS flag and the host of an http::Request, as the extensions the server layer sets
// (RemoteAddr, TlsInfo) and the request target carry them.
fn peer_of(req: &http::Request<Bytes>) -> (String, bool, String) {
    let remote = req.extensions().get::<RemoteAddr>().map(|ra| ra.0.clone()).unwrap_or_default();
    let host = req.uri().authority().map(std::string::ToString::to_string).unwrap_or_default();
    (remote, req.extensions().get::<TlsInfo>().is_some(), host)
}

fn view_of<'a>(req: &'a http::Request<Bytes>, peer: &'a (String, bool, String), trust: &'a SourceTrust) -> SourceReq<'a> {
    SourceReq { headers: req.headers(), remote: &peer.0, tls: peer.1, host: &peer.2, trust }
}

// setIfEmpty sets a forwarding header the request does not carry yet (or carries empty).
fn set_if_empty(headers: &mut http::HeaderMap, key: &'static str, value: &str) {
    if headers.get(key).is_none_or(|old| old.is_empty())
        && let Ok(header_value) = http::HeaderValue::from_str(value)
    {
        headers.insert(key, header_value);
    }
}

impl HeaderRewriter {
    pub fn rewrite(&self, req: &mut http::Request<Bytes>) {
        let peer = peer_of(req);
        // Forwarding this request attaches the node's own identity to it, so anything
        // the peer was not entitled to claim has to go first. X-Forwarded-For needs no
        // such handling: the reverse proxy appends the peer we actually saw, and the
        // receiving node reaches that entry before any the client injected to its
        // left. X-Real-IP and RFC 7239 Forwarded carry no chain, so a client's copy
        // would otherwise arrive at the next node vouched for by this one.
        if !trusts_forwarded_headers(&view_of(req, &peer, &self.trust)) {
            req.headers_mut().remove(X_REAL_IP);
            req.headers_mut().remove(FORWARDED);
        }

        if let Some((client_ip, _)) = net_split_host_port(&peer.0) {
            set_if_empty(req.headers_mut(), X_REAL_IP, &ipv6fix(&client_ip));
        }
        set_if_empty(req.headers_mut(), X_FORWARDED_PROTO, if peer.1 { "https" } else { "http" });
        let port = forwarded_port_of(&view_of(req, &peer, &self.trust));
        set_if_empty(req.headers_mut(), X_FORWARDED_PORT, &port);
        let host = req_host(&view_of(req, &peer, &self.trust));
        if host != "" {
            set_if_empty(req.headers_mut(), X_FORWARDED_HOST, &host);
        }
    }
}

fn forwarded_port_of(request: &SourceReq<'_>) -> String {
    if let Some((_, port)) = net_split_host_port(&req_host(request))
        && port != "" {
            return port;
        }

    if has_tls(request) {
        return "443".to_string();
    }

    "80".to_string()
}
