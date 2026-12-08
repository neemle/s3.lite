#![warn(unused_must_use)]
use crate::internal::handlers::proxy::{
    FORWARDED, RemoteAddr, SourceReq, SourceTrust, TlsInfo, X_FORWARDED_HOST, X_FORWARDED_PORT,
    X_FORWARDED_PROTO, X_REAL_IP, has_tls, net_split_host_port, req_host, trusts_forwarded_headers,
};
use axum::body::{Body, HttpBody as _};
use crate::prelude::Error;
use std::sync::Arc;

// http.ResponseWriter-ish error handler: (w, r, err) -> response
pub type ForwarderErrorHandler = Arc<dyn Fn(&http::Request<()>, Error) -> http::Response<Body> + Send + Sync>;

/// The HTTP transaction made by a forwarder.
#[doc(hidden)]
#[async_trait::async_trait]
pub trait ForwardTransport: Send + Sync {
    async fn forward(&self, request: http::Request<Body>) -> Result<http::Response<Body>, Error>;
}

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
    forwarder.rewriter = Some(HeaderRewriter { trust: forwarder.source_trust.clone(), transport: None });
    if forwarder.round_tripper.is_none() {
        forwarder.round_tripper = Some(http1_client());
    }

    forwarder
}

// The signed Host header of the client goes along as a header, so the forwarder speaks HTTP/1.1 only.
fn http1_client() -> reqwest::Client {
    reqwest::Client::builder().http1_only().build().expect("the TLS backend of the HTTP client initializes")
}

impl Forwarder {
    /// Configures the forwarder with a caller-provided transport.
    #[doc(hidden)]
    pub fn with_transport(mut self, transport: Arc<dyn ForwardTransport>) -> Self {
        self.rewriter = Some(HeaderRewriter { trust: self.source_trust.clone(), transport: Some(transport) });
        self
    }

    // ServeHTTP forwards HTTP traffic using the configured transport. Both bodies are relayed as they arrive.
    pub async fn serve_http<B: Into<Body>>(&self, in_req: http::Request<B>) -> http::Response<Body> {
        let in_req = in_req.map(Into::into);
        let in_head = head_of(&in_req);
        let out_req = self.outgoing_request(in_req);
        if let Some(transport) = self.rewriter.as_ref().and_then(|rewriter| rewriter.transport.as_ref()) {
            return self.finish_request(&in_head, transport.forward(out_req).await);
        }
        let result = self.send(out_req).await;
        self.complete_request(&in_head, result)
    }

    async fn send(&self, out_req: http::Request<Body>) -> reqwest::Result<reqwest::Response> {
        let (mut head, body) = out_req.into_parts();
        let body = upstream_body(&mut head.headers, body);
        let mut request = self
            .round_tripper
            .as_ref()
            .unwrap()
            .request(head.method, head.uri.to_string())
            .headers(head.headers);
        if let Some(body) = body {
            request = request.body(body);
        }
        request.send().await
    }

    fn complete_request(
        &self,
        in_head: &http::Request<()>,
        result: reqwest::Result<reqwest::Response>,
    ) -> http::Response<Body> {
        self.finish_request(in_head, result.map(relayed).map_err(Error::from))
    }

    fn finish_request(
        &self,
        in_head: &http::Request<()>,
        response: Result<http::Response<Body>, Error>,
    ) -> http::Response<Body> {
        match response {
            Ok(response) => response,
            Err(error) => match &self.error_handler {
                Some(handler) => handler(in_head, error),
                None => self.custom_err_handler(in_head, error),
            },
        }
    }

    // The request sent upstream: the incoming one aimed at the incoming target, with the forwarding headers rewritten.
    fn outgoing_request<B>(&self, mut out_req: http::Request<B>) -> http::Request<B> {
        let target = out_req.uri().clone();
        // Director: f.modifyRequest(req, inReq.URL)
        self.modify_request(&mut out_req, &target);
        out_req
    }

    // customErrHandler is originally implemented to avoid having the following error
    //
    // `http: proxy error: context canceled` printed by the reference
    pub(crate) fn custom_err_handler(&self, _r: &http::Request<()>, err: Error) -> http::Response<Body> {
        if let Some(logger) = &self.logger {
            logger(&err);
        }
        http::Response::builder().status(http::StatusCode::BAD_GATEWAY).body(Body::empty()).unwrap()
    }

    // Modify the request to handle the target URL
    pub(crate) fn modify_request<B>(&self, out_req: &mut http::Request<B>, target: &http::Uri) {
        // the request already goes to the target: it is a copy of the incoming request, the target is its URI
        // Do not pass client Host header unless requested.
        if !self.pass_host
            && let Some(authority) = target.authority()
        {
            // an authority is always a valid header value
            let _ = http::HeaderValue::from_str(authority.as_str()).map(|host| out_req.headers_mut().insert(http::header::HOST, host));
        }

        *out_req.version_mut() = http::Version::HTTP_11;

        self.rewriter.as_ref().unwrap().rewrite(out_req);
    }
}

// The head of the incoming request, which the error handler sees after the body went upstream.
fn head_of<B>(request: &http::Request<B>) -> http::Request<()> {
    let mut head = http::Request::new(());
    *head.method_mut() = request.method().clone();
    *head.uri_mut() = request.uri().clone();
    *head.version_mut() = request.version();
    *head.headers_mut() = request.headers().clone();
    *head.extensions_mut() = request.extensions().clone();
    head
}

// The body of the upstream request: none when there is nothing to send. A body of a known length declares it, so that
// it is not sent in chunks.
fn upstream_body(headers: &mut http::HeaderMap, body: Body) -> Option<reqwest::Body> {
    if body.is_end_stream() {
        return None;
    }
    if let Some(length) = body.size_hint().exact() {
        headers.entry(http::header::CONTENT_LENGTH).or_insert_with(|| length.into());
    }
    Some(reqwest::Body::wrap_stream(body.into_data_stream()))
}

// The upstream answer as the response of the forwarder.
fn relayed(response: reqwest::Response) -> http::Response<Body> {
    http::Response::<reqwest::Body>::from(response).map(Body::new)
}

// headerRewriter is responsible for removing hop-by-hop headers and setting forwarding headers
#[derive(Clone)]
pub struct HeaderRewriter {
    trust: Arc<SourceTrust>,
    transport: Option<Arc<dyn ForwardTransport>>,
}

// Clean up IP in case if it is ipv6 address and it has {zone} information in it, like
// "[fe80::d806:a55d:eb1b:49cc%vEthernet (vmxnet3 Ethernet Adapter - Virtual Switch)]:64692"
pub fn ipv6fix(client_ip: &str) -> String {
    client_ip.split('%').next().unwrap_or("").to_string()
}

// peerOf - the peer address, the TLS flag and the host of an http::Request, as the extensions the server layer sets
// (RemoteAddr, TlsInfo) and the request target carry them.
fn peer_of<B>(req: &http::Request<B>) -> (String, bool, String) {
    let remote = req.extensions().get::<RemoteAddr>().map(|ra| ra.0.clone()).unwrap_or_default();
    let host = req.uri().authority().map(std::string::ToString::to_string).unwrap_or_default();
    (remote, req.extensions().get::<TlsInfo>().is_some(), host)
}

fn view_of<'a, B>(req: &'a http::Request<B>, peer: &'a (String, bool, String), trust: &'a SourceTrust) -> SourceReq<'a> {
    SourceReq { headers: req.headers(), remote: &peer.0, tls: peer.1, host: &peer.2, trust }
}

// setIfEmpty sets a forwarding header the request does not carry yet (or carries empty).
fn set_if_empty(headers: &mut http::HeaderMap, key: &'static str, value: &str) {
    if headers.get(key).is_none_or(|old| old.is_empty()) {
        // the values set here are addresses, ports and host names: valid header values
        let _ = http::HeaderValue::from_str(value).map(|forwarded| headers.insert(key, forwarded));
    }
}

impl HeaderRewriter {
    pub(crate) fn rewrite<B>(&self, req: &mut http::Request<B>) {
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

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "forwarder_tests.rs"]
mod proxy_tests;
