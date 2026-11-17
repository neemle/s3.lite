//! The request view of the REST surfaces: what a handler reads of the request, without the net/http-style shim.
use crate::internal::http::ConnMeta;
use axum::body::Body;
use bytes::Bytes;
use futures::TryStreamExt;
use futures::stream::BoxStream;
use s3lite_ctx::Ctx;
use s3lite_services::cmd::ReqHead;

/// The body of a request as `AsyncRead`.
pub type BodyReader = tokio_util::io::StreamReader<BoxStream<'static, std::io::Result<Bytes>>, Bytes>;

/// A request as the REST handlers see it: head, decoded query, the body and the request context.
pub struct RestReq {
    pub method: ::http::Method,
    pub uri: ::http::Uri,
    pub headers: ::http::HeaderMap,
    /// Ends when the response is complete or the client connection goes away.
    pub ctx: Ctx,
    /// Peer address `host:port` (empty when the request did not come through the server loop).
    pub remote: String,
    /// TLS state of the connection (None on plain HTTP): the client certificates of the handshake.
    pub tls: Option<s3lite_tlskit::TlsConnInfo>,
    query: Vec<(String, String)>,
    content_length: i64,
    body: std::sync::Mutex<Option<Body>>,
}

impl RestReq {
    pub fn new(req: axum::extract::Request) -> RestReq {
        let (parts, body) = req.into_parts();
        let meta = parts.extensions.get::<ConnMeta>().cloned();
        let query = parts.uri.query().map(|q| url::form_urlencoded::parse(q.as_bytes()).into_owned().collect()).unwrap_or_default();
        let content_length = declared_length(&parts.headers, &body);
        RestReq {
            method: parts.method,
            uri: parts.uri,
            headers: parts.headers,
            ctx: meta.as_ref().map_or_else(Ctx::background, |m| m.req_ctx.clone()),
            remote: meta.as_ref().map(|m| m.remote.clone()).unwrap_or_default(),
            tls: meta.and_then(|m| m.tls),
            query,
            content_length,
            body: std::sync::Mutex::new(Some(body)),
        }
    }

    /// The first value of a query parameter, or "".
    pub fn form(&self, key: &str) -> String {
        self.query.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()).unwrap_or_default()
    }

    /// All values of a query parameter, in request order.
    pub fn form_values(&self, key: &str) -> Vec<String> {
        self.query.iter().filter(|(k, _)| k == key).map(|(_, v)| v.clone()).collect()
    }

    pub fn has_form(&self, key: &str) -> bool {
        self.query.iter().any(|(k, _)| k == key)
    }

    /// A header value as text ("" when absent or not text).
    pub fn header(&self, name: &str) -> &str {
        self.headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or("")
    }

    /// The declared body length: the Content-Length value, 0 for a request without body, -1 when the length is unknown
    /// (chunked).
    pub fn content_length(&self) -> i64 {
        self.content_length
    }

    fn take_body(&mut self) -> Body {
        self.body.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner).take().unwrap_or_else(Body::empty)
    }

    /// Takes the body as a reader (an empty one the second time).
    pub fn body_reader(&mut self) -> BodyReader {
        let body = self.take_body();
        let stream: BoxStream<'static, std::io::Result<Bytes>> = Box::pin(body.into_data_stream().map_err(std::io::Error::other));
        tokio_util::io::StreamReader::new(stream)
    }

    /// Takes the body as a stream of chunks (an empty one the second time).
    pub fn body_stream(&mut self) -> BoxStream<'static, std::io::Result<Bytes>> {
        let body = self.take_body();
        Box::pin(body.into_data_stream().map_err(std::io::Error::other))
    }

    /// Reads the whole body, at most `limit` bytes.
    pub async fn body_bytes(&mut self, limit: usize) -> anyhow::Result<Bytes> {
        let body = self.take_body();
        Ok(axum::body::to_bytes(body, limit).await?)
    }
}

/// Go's `Request.ContentLength` for a server request.
fn declared_length(headers: &::http::HeaderMap, body: &Body) -> i64 {
    use hyper::body::Body as _;
    if let Some(n) = headers.get(::http::header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<i64>().ok()) {
        return n;
    }
    if body.is_end_stream() {
        return 0;
    }
    body.size_hint().exact().map_or(-1, |n| n as i64)
}

impl RestReq {
    /// The head of the request as plain data, for the authentication and the policy condition values.
    pub fn head(&self) -> ReqHead {
        ReqHead::new(&self.method, &self.uri, &self.headers, &self.remote, self.tls.is_some()).with_content_length(self.content_length)
    }

    /// The request as the net/http-style shim sees it, for the loggers (they still take the shim type). Only the head is
    /// carried over, not the body.
    pub fn to_shim(&self) -> crate::vendor::net_http::Request {
        let raw = self.uri.path_and_query().map_or("/", |p| p.as_str());
        let mut url = s3lite_urlkit::ParseRequestURI(raw).unwrap_or_default();
        let host = self.header("host").to_string();
        url.Host = host.clone();
        let mut r = crate::vendor::net_http::Request::new(self.method.as_str(), url);
        for (k, v) in &self.headers {
            r.Header.AddBytes(k.as_str(), v.as_bytes());
        }
        r.Host = host;
        r.RequestURI = raw.to_string();
        r.RemoteAddr = self.remote.clone();
        r.TLS = self.tls.clone();
        r.ContentLength = self.content_length;
        r.SetContext(self.ctx.clone());
        r
    }
}
