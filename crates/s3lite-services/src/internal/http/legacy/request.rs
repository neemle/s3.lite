//! The shim `Request` of a hyper request: what net/http's server hands a `Handler`.
use crate::vendor::net_http as nh;
use axum::body::{Body, HttpBody};
use futures::TryStreamExt;
use s3lite_http::internal::http::ConnMeta;
use s3lite_urlkit as nu;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

type BodyReader = Pin<Box<dyn tokio::io::AsyncRead + Send>>;

/// AsyncRead handle on the request body stream; every clone reads the same stream.
pub(super) struct sharedIncoming(Arc<std::sync::Mutex<BodyReader>>, Arc<AtomicBool>);

impl sharedIncoming {
    /// Did anybody read from the stream?
    pub(super) fn was_polled(&self) -> bool {
        self.1.load(Ordering::SeqCst)
    }
}

impl tokio::io::AsyncRead for sharedIncoming {
    fn poll_read(self: Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        self.1.store(true, Ordering::SeqCst);
        let mut g = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        g.as_mut().poll_read(cx, buf)
    }
}

/// drainRequestBody discards the unread part of a request body (up to maxDrainBytes / maxDrainTime).
pub(super) async fn drainRequestBody(mut body: sharedIncoming) {
    use tokio::io::AsyncReadExt;
    const maxDrainBytes: u64 = 256 << 20;
    const maxDrainTime: std::time::Duration = std::time::Duration::from_secs(30);
    let _ = tokio::time::timeout(maxDrainTime, async {
        let mut buf = vec![0u8; 64 << 10];
        let mut total: u64 = 0;
        loop {
            match body.read(&mut buf).await {
                Ok(0) | Err(_) => return,
                Ok(n) => {
                    total += n as u64;
                    if total >= maxDrainBytes {
                        return;
                    }
                }
            }
        }
    })
    .await;
}

/// The shim request, and what the bridge needs to finish the request: the handle that drains the unread body.
pub(super) struct Incoming {
    pub request: nh::Request,
    pub drain: sharedIncoming,
    pub expect100: bool,
}

/// The Content-Length net/http reports: no Content-Length and no Transfer-Encoding means an empty body (0), not unknown
/// (-1); HTTP/2 has no Transfer-Encoding, so a request with a body but no Content-Length is of unknown length.
fn declared_length(header: &nh::Header, major: i32, emptyBody: bool) -> i64 {
    match header.Get("Content-Length").parse::<i64>() {
        Ok(n) => n,
        Err(_) if header.Has("Transfer-Encoding") || (major == 2 && !emptyBody) => -1,
        Err(_) => 0,
    }
}

fn header_of(headers: &http::HeaderMap) -> nh::Header {
    let mut header = nh::Header::new();
    for (k, v) in headers.iter() {
        // header values are arbitrary bytes (Go keeps them as is): keep every byte (see msgp::GoStringFromBytes)
        header.AddBytes(k.as_str(), v.as_bytes());
    }
    header
}

fn protocol_of(version: http::Version) -> (i32, i32) {
    match version {
        http::Version::HTTP_10 => (1, 0),
        http::Version::HTTP_2 => (2, 0),
        _ => (1, 1),
    }
}

/// The request body as a stream reader that the handler and the drain share.
fn shared_body(body: Body) -> sharedIncoming {
    let stream = body.into_data_stream().map_err(std::io::Error::other);
    let reader: BodyReader = Box::pin(tokio_util::io::StreamReader::new(Box::pin(stream)));
    sharedIncoming(Arc::new(std::sync::Mutex::new(reader)), Arc::new(AtomicBool::new(false)))
}

/// The request line, host, protocol and peer of the shim request (headers and body are set by the caller).
fn request_head(parts: &http::request::Parts, meta: &ConnMeta, header: &nh::Header) -> nh::Request {
    let rawURI = parts.uri.path_and_query().map(|p| p.as_str().to_string()).unwrap_or_else(|| "/".to_string());
    let mut u = nu::ParseRequestURI(&rawURI).unwrap_or_default();
    // HTTP/2 carries the host in :authority, HTTP/1 in the Host header
    let host = match header.Get("Host") {
        h if !h.is_empty() => h,
        _ => parts.uri.authority().map(|a| a.as_str().to_string()).unwrap_or_default(),
    };
    u.Host = host.clone();
    let mut r = nh::Request::new(parts.method.as_str(), u);
    r.Host = host;
    r.RequestURI = rawURI;
    let (maj, min) = protocol_of(parts.version);
    r.Proto = format!("HTTP/{maj}.{min}");
    r.ProtoMajor = maj;
    r.ProtoMinor = min;
    r.RemoteAddr = meta.remote.clone();
    r.TLS = meta.tls.clone();
    r
}

/// Builds what net/http's server hands a handler for this request.
pub(super) fn shim_request(parts: &http::request::Parts, meta: &ConnMeta, body: Body) -> Incoming {
    let emptyBody = body.is_end_stream();
    let header = header_of(&parts.headers);
    let mut r = request_head(parts, meta, &header);
    r.ContentLength = declared_length(&header, r.ProtoMajor, emptyBody);
    let expect100 = header.Get("Expect").eq_ignore_ascii_case("100-continue");
    r.Header = header;
    let shared = shared_body(body);
    let drain = sharedIncoming(shared.0.clone(), shared.1.clone());
    r.Body = nh::Body::from_async_reader(shared);
    // the request context ends when the handler returns or the client connection goes away
    r.ctx = Some(meta.req_ctx.child());
    Incoming { request: r, drain, expect100 }
}
