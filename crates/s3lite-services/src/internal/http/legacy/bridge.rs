//! Runs a shim `net/http` handler as the fallback service of the server.
//!
//! The hyper request becomes a shim `Request` (see `request`), the handler writes to a channel-backed `ResponseWriter`
//! (see `writer`) on a task of its own, and the reply head the handler produced becomes the hyper response whose body
//! streams what the handler writes.
use super::request::{Incoming, drainRequestBody, shim_request};
use super::writer::{Head, WriterParts, chanResponseWriter};
use crate::vendor::net_http as nh;
use axum::body::Body;
use futures::FutureExt;
use futures::future::BoxFuture;
use nh::ResponseWriter as _;
use s3lite_http::internal::http::{ConnMeta, Server};
use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The legacy router as a tower service.
#[derive(Clone)]
pub struct LegacyService {
    handler: nh::Handler,
}

impl tower::Service<http::Request<Body>> for LegacyService {
    type Response = http::Response<Body>;
    type Error = Infallible;
    type Future = BoxFuture<'static, Result<http::Response<Body>, Infallible>>;

    fn poll_ready(&mut self, _cx: &mut std::task::Context<'_>) -> std::task::Poll<Result<(), Infallible>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn call(&mut self, req: http::Request<Body>) -> Self::Future {
        let handler = self.handler.clone();
        Box::pin(async move { Ok(serve_legacy(handler, req).await) })
    }
}

/// `Server::UseHandler`: the shim handler as the server's fallback service.
pub trait ServerLegacyExt {
    /// UseHandler configures the final (shim) handler of this HTTP *Server.
    fn UseHandler(&mut self, h: nh::Handler) -> &mut Server;
}

impl ServerLegacyExt for Server {
    fn UseHandler(&mut self, h: nh::Handler) -> &mut Server {
        self.UseFallback(LegacyService { handler: h })
    }
}

/// What the task that runs the handler owns.
struct HandlerRun {
    handler: nh::Handler,
    incoming: Incoming,
    writer: chanResponseWriter,
    aborted: Arc<AtomicBool>,
    meta: ConnMeta,
}

async fn serve_legacy(handler: nh::Handler, req: http::Request<Body>) -> http::Response<Body> {
    let (parts, body) = req.into_parts();
    let meta = parts.extensions.get::<ConnMeta>().cloned().unwrap_or_else(ConnMeta::detached);
    let incoming = shim_request(&parts, &meta, body);
    let (head_tx, head_rx) = tokio::sync::oneshot::channel();
    let (body_tx, body_rx) = tokio::sync::mpsc::channel::<bytes::Bytes>(16);
    // set when the handler panicked after the reply head went out: the body stream then fails and hyper cuts the connection
    let aborted = Arc::new(AtomicBool::new(false));
    let writer = chanResponseWriter::new(WriterParts { head_tx, body_tx, meta: meta.clone() });
    tokio::spawn(run_handler(HandlerRun { handler, incoming, writer, aborted: aborted.clone(), meta }));
    // a handler that panicked or dropped its writer before the head went out: 500
    let head = head_rx.await.unwrap_or_else(|_| (500, nh::Header::new()));
    response_of(head, body_rx, aborted)
}

/// The handler call and the end of the request: the reply is completed, the context ends, the unread body is drained.
async fn run_handler(run: HandlerRun) {
    let HandlerRun { handler, incoming, mut writer, aborted, meta } = run;
    let Incoming { mut request, drain, expect100 } = incoming;
    // net/http recovers a handler panic per request (it never reaches the accept loop or other connections)
    let served = std::panic::AssertUnwindSafe(handler.ServeHTTP(&mut writer, &mut request)).catch_unwind().await;
    if let Err(rec) = served {
        recoverHandlerPanic(&mut writer, &request, &meta, rec.as_ref(), &aborted);
    }
    finish_reply(&mut writer).await;
    drop(writer); // completes the response
    request.Context().cancel();
    // net/http discards what is left of the request body so the reply reaches a client that is still sending
    // (and the connection can be reused); bounded here by size and time.
    if !expect100 || drain.was_polled() {
        drainRequestBody(drain).await;
    }
}

/// Completes the reply of a handler that returned: the implicit 200, `Content-Length: 0` for a reply without a body, the
/// head that was held back for sniffing, and what sync Writes queued.
async fn finish_reply(w: &mut chanResponseWriter) {
    if !w.wroteHeader {
        nh::ResponseWriter::WriteHeader(w, 200);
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
}

// panicMessage - the text of a panic payload (`panic!("..")` carries a &str or a String).
fn panicMessage(rec: &(dyn std::any::Any + Send)) -> String {
    match (rec.downcast_ref::<&str>(), rec.downcast_ref::<String>()) {
        (Some(s), _) => s.to_string(),
        (_, Some(s)) => s.clone(),
        _ => "panic with a non-string payload".to_string(),
    }
}

// recoverHandlerPanic - what net/http does when a handler panics: the panic is logged and only this request ends. The
// reply is a bare 500 when the head has not gone out yet (s3.lite's criticalErrorHandler, further out, answers InternalError
// before this is reached); once the head is out the connection is cut, as net/http does, so the client sees the failure.
fn recoverHandlerPanic(w: &mut chanResponseWriter, r: &nh::Request, meta: &ConnMeta, rec: &(dyn std::any::Any + Send), aborted: &AtomicBool) {
    meta.log(&format!("http: panic serving {}: {} {}: {}", r.RemoteAddr, r.Method, r.RequestURI, panicMessage(rec)));
    if w.head_tx.is_none() {
        aborted.store(true, Ordering::SeqCst);
        return;
    }
    // a head held back for content sniffing was never sent: replace it
    w.pending = None;
    w.wroteHeader = false;
    w.header = nh::Header::new();
    nh::Error(w, "Internal Server Error", 500);
}

/// The reply head as a hyper response whose body streams what the handler writes.
fn response_of((status, hdr): Head, body_rx: tokio::sync::mpsc::Receiver<bytes::Bytes>, aborted: Arc<AtomicBool>) -> http::Response<Body> {
    let mut resp = http::Response::builder().status(http::StatusCode::from_u16(status as u16).unwrap_or(http::StatusCode::OK));
    // net/http writes the response header sorted by key (Header.Write -> sortedKeyValues)
    let mut sortedHdr: Vec<(&String, &Vec<String>)> = hdr.iter().collect();
    sortedHdr.sort_by(|a, b| a.0.cmp(b.0));
    for (k, vs) in sortedHdr {
        // net/http drops a handler's Content-Length for a status that has no body (the handlers write `Content-Length: 0`
        // with their 204 responses; Go sends none)
        if (status == 204 || (100..200).contains(&status)) && k.eq_ignore_ascii_case("content-length") {
            continue;
        }
        for v in vs {
            if let (Ok(n), Ok(v)) = (http::HeaderName::from_bytes(k.as_bytes()), http::HeaderValue::from_bytes(&hdr.WireBytes(v))) {
                resp = resp.header(n, v);
            }
        }
    }
    // a protocol switch has no body (and the handler stays busy for as long as the new protocol runs)
    let body = if status == 101 { Body::empty() } else { Body::from_stream(body_stream(body_rx, aborted)) };
    resp.body(body).expect("response head")
}

/// The body chunks the handler wrote; the stream fails when the handler panicked after the reply started.
fn body_stream(rx: tokio::sync::mpsc::Receiver<bytes::Bytes>, aborted: Arc<AtomicBool>) -> impl futures::Stream<Item = std::io::Result<bytes::Bytes>> {
    futures::stream::unfold((rx, aborted), |(mut rx, aborted)| async move {
        match rx.recv().await {
            Some(b) => Some((Ok(b), (rx, aborted))),
            None if aborted.swap(false, Ordering::SeqCst) => {
                let err = std::io::Error::new(std::io::ErrorKind::ConnectionAborted, "handler panicked after the reply started");
                Some((Err(err), (rx, aborted)))
            }
            None => None,
        }
    })
}
