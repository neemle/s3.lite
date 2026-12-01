//! PORT OF go-src/internal/handlers/forwarder.go (234 lines)
#![warn(unused_must_use)]
use crate::internal::handlers::proxy::{
    FORWARDED, RemoteAddr, SourceReq, SourceTrust, TlsInfo, X_FORWARDED_HOST, X_FORWARDED_PORT,
    X_FORWARDED_PROTO, X_REAL_IP, has_tls, net_split_host_port, req_host, trusts_forwarded_headers,
};
use bytes::Bytes;
use crate::prelude::Error;
use std::sync::Arc;

// http.ResponseWriter-ish error handler: (w, r, err) -> response
pub type ForwarderErrorHandler = Arc<dyn Fn(&http::Request<Bytes>, Error) -> http::Response<Bytes> + Send + Sync>;

/// The buffered HTTP transaction made by a forwarder.
#[doc(hidden)]
#[async_trait::async_trait]
pub trait ForwardTransport: Send + Sync {
    async fn forward(&self, request: http::Request<Bytes>) -> Result<http::Response<Bytes>, Error>;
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
        forwarder.round_tripper = Some(reqwest::Client::new()); // http.DefaultTransport
    }

    forwarder
}

impl Forwarder {
    /// Configures the forwarder with a caller-provided buffered transport.
    #[doc(hidden)]
    pub fn with_transport(mut self, transport: Arc<dyn ForwardTransport>) -> Self {
        self.rewriter = Some(HeaderRewriter { trust: self.source_trust.clone(), transport: Some(transport) });
        self
    }

    // ServeHTTP forwards HTTP traffic using the configured transport
    pub async fn serve_http(&self, in_req: http::Request<Bytes>) -> http::Response<Bytes> {
        let out_req = self.outgoing_request(&in_req);
        if let Some(transport) = self.rewriter.as_ref().and_then(|rewriter| rewriter.transport.as_ref()) {
            return self.finish_request(&in_req, transport.forward(out_req).await);
        }
        let (head, body) = out_req.into_parts();
        let result = self.round_tripper.as_ref().unwrap()
            .request(head.method, head.uri.to_string())
            .headers(head.headers)
            .body(body)
            .send()
            .await;
        self.complete_request(&in_req, result).await
    }

    async fn complete_request(
        &self,
        in_req: &http::Request<Bytes>,
        result: reqwest::Result<reqwest::Response>,
    ) -> http::Response<Bytes> {
        let response = match result {
            Ok(response) => relayed(response).await,
            Err(error) => Err(error),
        };
        self.finish_request(in_req, response.map_err(Error::from))
    }

    fn finish_request(
        &self,
        in_req: &http::Request<Bytes>,
        response: Result<http::Response<Bytes>, Error>,
    ) -> http::Response<Bytes> {
        match response {
            Ok(response) => response,
            Err(error) => match &self.error_handler {
                Some(handler) => handler(in_req, error),
                None => self.custom_err_handler(in_req, error),
            },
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
        if let Some(logger) = &self.logger {
            logger(&err);
        }
        http::Response::builder().status(http::StatusCode::BAD_GATEWAY).body(Bytes::new()).unwrap()
    }

    // Modify the request to handle the target URL
    pub(crate) fn modify_request(&self, out_req: &mut http::Request<Bytes>, target: &http::Uri) {
        // the request already goes to the target: it is a copy of the incoming request, the target is its URI
        // Do not pass client Host header unless requested.
        if !self.pass_host
            && let Some(authority) = target.authority()
        {
            // an authority is always a valid header value
            let _ = http::HeaderValue::from_str(authority.as_str()).map(|host| out_req.headers_mut().insert(http::header::HOST, host));
        }

        // TODO: only supports HTTP 1.1 for now.
        *out_req.version_mut() = http::Version::HTTP_11;

        self.rewriter.as_ref().unwrap().rewrite(out_req);
    }
}

// The upstream answer as the response of the forwarder (buffered).
async fn relayed(response: reqwest::Response) -> reqwest::Result<http::Response<Bytes>> {
    let mut builder = http::Response::builder().status(response.status());
    for (name, header_value) in response.headers().iter() {
        builder = builder.header(name, header_value);
    }
    let body = response.bytes().await?;
    Ok(builder.body(body).unwrap())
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
    if headers.get(key).is_none_or(|old| old.is_empty()) {
        // the values set here are addresses, ports and host names: valid header values
        let _ = http::HeaderValue::from_str(value).map(|forwarded| headers.insert(key, forwarded));
    }
}

impl HeaderRewriter {
    pub(crate) fn rewrite(&self, req: &mut http::Request<Bytes>) {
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
