//! The bridge from a surface route to a handler written against the net/http-style shim: the axum request becomes a shim
//! request (head, path variables, body stream, peer address), the handler runs with a channel-backed response writer, and
//! what it writes comes back as an axum response. Transitional: a handler that is ported to axum types does not use it,
//! and it goes away with the shim.
use super::*;
use axum::body::Body;
use axum::response::Response;
use futures::TryStreamExt;
use std::collections::HashMap as StdHashMap;

/// Go's `Request.ContentLength` of a server request.
fn declared_length(headers: &hyper::HeaderMap, body: &Body) -> i64 {
    use hyper::body::Body as _;
    if let Some(n) = headers.get(hyper::header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<i64>().ok()) {
        return n;
    }
    if headers.contains_key(hyper::header::TRANSFER_ENCODING) {
        return -1;
    }
    if body.is_end_stream() { 0 } else { body.size_hint().exact().map_or(-1, |n| n as i64) }
}

fn shim_header(headers: &hyper::HeaderMap) -> nh::Header {
    let mut header = nh::Header::new();
    for (k, v) in headers {
        // header values are arbitrary bytes (Go keeps them as is): keep every byte
        header.AddBytes(k.as_str(), v.as_bytes());
    }
    header
}

/// The shim request of an axum request. `vars` are the path and query variables the route captured (`mux.Vars`).
fn shim_request(parts: &hyper::http::request::Parts, body: Body, meta: &ConnMeta, vars: StdHashMap<String, String>) -> nh::Request {
    let raw_uri = parts.uri.path_and_query().map_or_else(|| "/".to_string(), |p| p.as_str().to_string());
    let mut url = nu::ParseRequestURI(&raw_uri).unwrap_or_default();
    let header = shim_header(&parts.headers);
    let host = match header.Get("Host") {
        h if !h.is_empty() => h,
        _ => parts.uri.authority().map(|a| a.as_str().to_string()).unwrap_or_default(),
    };
    url.Host = host.clone();
    let mut r = nh::Request::new(parts.method.as_str(), url);
    let (major, minor) = match parts.version {
        hyper::Version::HTTP_10 => (1, 0),
        hyper::Version::HTTP_2 => (2, 0),
        _ => (1, 1),
    };
    r.Host = host;
    r.RequestURI = raw_uri;
    r.Proto = format!("HTTP/{major}.{minor}");
    (r.ProtoMajor, r.ProtoMinor) = (major, minor);
    r.RemoteAddr = meta.remote.clone();
    r.TLS = meta.tls.clone();
    r.ContentLength = declared_length(&parts.headers, &body);
    r.Header = header;
    let stream = body.into_data_stream().map_err(std::io::Error::other);
    r.Body = nh::Body::from_async_reader(tokio_util::io::StreamReader::new(Box::pin(stream)));
    r.ctx = Some(meta.req_ctx.clone());
    r.muxVars = vars;
    r
}

/// Runs the handler of a request on a task of its own with a channel-backed writer; the writer's head and body come back
/// through the channels.
fn run_handler(handler: nh::Handler, mut r: nh::Request, meta: &ConnMeta, aborted: Arc<std::sync::atomic::AtomicBool>) -> (tokio::sync::oneshot::Receiver<(i32, nh::Header)>, tokio::sync::mpsc::Receiver<bytes::Bytes>) {
    let (head_tx, head_rx) = tokio::sync::oneshot::channel();
    let (body_tx, body_rx) = tokio::sync::mpsc::channel::<bytes::Bytes>(16);
    let (upgradeSlot, h2) = (meta.upgrade_slot(), meta.is_h2());
    tokio::spawn(async move {
        let mut w = chanResponseWriter { header: nh::Header::new(), wroteHeader: false, head_tx: Some(head_tx), body_tx, upgrade: upgradeSlot, h2, pending: None, spill: Default::default() };
        // net/http recovers a handler panic per request (it never reaches the accept loop or other connections)
        if let Err(rec) = std::panic::AssertUnwindSafe(handler.ServeHTTP(&mut w, &mut r)).catch_unwind().await {
            recoverHandlerPanic(&mut w, &r, rec.as_ref(), &None, &aborted);
        }
        if !w.wroteHeader {
            nh::ResponseWriter::WriteHeader(&mut w, 200);
        }
        // net/http sets "Content-Length: 0" for a reply the handler finished without writing a body
        if let Some((_, hdr)) = w.pending.as_mut()
            && !hdr.Has("Content-Length")
            && !hdr.Has("Transfer-Encoding")
        {
            hdr.Set("Content-Length", "0");
        }
        w.sendPending(&[]);
        let _ = w.drainSpilled().await; // what sync Writes queued: wait for the client to take it
    });
    (head_rx, body_rx)
}

/// The reply head of what the handler wrote: status and headers.
fn reply_head(status: i32, hdr: &nh::Header) -> hyper::http::response::Builder {
    let mut resp = hyper::Response::builder().status(hyper::StatusCode::from_u16(status as u16).unwrap_or(hyper::StatusCode::OK));
    for (k, vs) in hdr.iter() {
        // net/http drops a handler's Content-Length for a status that has no body
        if (status == 204 || (100..200).contains(&status)) && k.eq_ignore_ascii_case("content-length") {
            continue;
        }
        for v in vs {
            if let (Ok(n), Ok(v)) = (hyper::header::HeaderName::from_bytes(k.as_bytes()), hyper::header::HeaderValue::from_bytes(&hdr.WireBytes(v))) {
                resp = resp.header(n, v);
            }
        }
    }
    resp
}

/// The reply body: what the handler writes; it fails when the handler panicked after the head went out, so that hyper cuts
/// the connection.
fn reply_body(body_rx: tokio::sync::mpsc::Receiver<bytes::Bytes>, aborted: Arc<std::sync::atomic::AtomicBool>) -> Body {
    let stream = futures::stream::unfold((body_rx, aborted), |(mut rx, aborted)| async move {
        match rx.recv().await {
            Some(b) => Some((Ok::<_, std::io::Error>(b), (rx, aborted))),
            None if aborted.swap(false, std::sync::atomic::Ordering::SeqCst) => {
                let err = std::io::Error::new(std::io::ErrorKind::ConnectionAborted, "handler panicked after the reply started");
                Some((Err(err), (rx, aborted)))
            }
            None => None,
        }
    });
    Body::from_stream(futures::StreamExt::fuse(stream))
}

/// Runs the handler on the request and answers with what it wrote. `vars` are the route variables.
pub async fn serve_shim(handler: nh::Handler, vars: StdHashMap<String, String>, req: axum::extract::Request) -> Response {
    let (parts, body) = req.into_parts();
    let meta = parts.extensions.get::<ConnMeta>().cloned().unwrap_or_else(ConnMeta::detached);
    let r = shim_request(&parts, body, &meta, vars);
    // set when the handler panicked after the reply head went out
    let aborted = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (head_rx, body_rx) = run_handler(handler, r, &meta, aborted.clone());
    let (status, hdr) = head_rx.await.unwrap_or_else(|_| (500, nh::Header::new())); // handler panicked / dropped the writer
    // a protocol switch has no body (and the handler stays busy for as long as the new protocol runs)
    let body = if status == 101 { Body::empty() } else { reply_body(body_rx, aborted) };
    reply_head(status, &hdr).body(body).unwrap_or_else(|_| Response::new(Body::empty()))
}
