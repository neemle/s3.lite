//! The outermost layer of the front. It opens the call of the request (id, clock, the request as the legacy helpers see
//! it), counts the bytes of both bodies, gives the response its identity headers (`x-amz-request-id`, `x-amz-id-2`, the
//! server name) and the request id of the error documents s3s wrote, and registers the closing work of the call
//! (statistics, audit entry, trace event) with the end of the response body: a GET streams after the service returned.
use crate::call::{Call, SharedCall};
use crate::stats::{self, Ended};
use crate::track::{self, Tally};
use crate::{audit, errdoc, trace};
use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use http::{HeaderMap, HeaderName, HeaderValue};
use s3lite_services::cmd::{AppState, SrvStoreName};
use std::sync::Arc;
use std::time::Duration;

pub(crate) async fn envelope(State(state): State<&'static AppState>, mut req: Request, next: Next) -> Response {
    let call: SharedCall = Arc::new(Call::begin(state, &req));
    req.extensions_mut().insert(call.clone());
    req.extensions_mut().insert(call.request_id());
    let received = Arc::new(Tally::default());
    let req = count_request(req, &call, &received);
    let resp = next.run(req).await;
    let resp = errdoc::complete(&call, resp).await;
    seal(call, resp, received)
}

fn count_request(req: Request, call: &Call, received: &Arc<Tally>) -> Request {
    let (parts, body) = req.into_parts();
    Request::from_parts(parts, track::count(body, received.clone(), call.clock, None))
}

/// The response with its identity headers; the closing work of the call runs when its body ended.
fn seal(call: SharedCall, mut resp: Response, received: Arc<Tally>) -> Response {
    identify(resp.headers_mut(), &call);
    let head = Head::of(&call, &resp);
    let sent = Arc::new(Tally::default());
    let ended = sent.clone();
    let done: track::Done = Box::new(move || close(&call, head, &received, &ended));
    let (parts, body) = resp.into_parts();
    Response::from_parts(parts, track::count(body, sent, std::time::Instant::now(), Some(done)))
}

/// What is known of the response when its head is ready.
struct Head {
    status: u16,
    headers: HeaderMap,
    header_bytes: usize,
    /// Time from the request's arrival to the response head (the first byte of the body is counted on top of it).
    ready_after: Duration,
}

impl Head {
    fn of(call: &Call, resp: &Response) -> Head {
        let keep = audit::enabled() || trace::wanted(call);
        Head {
            status: resp.status().as_u16(),
            headers: if keep { resp.headers().clone() } else { HeaderMap::new() },
            header_bytes: resp.headers().iter().map(|(k, v)| k.as_str().len() + v.len() + 4).sum(),
            ready_after: call.clock.elapsed(),
        }
    }
}

/// Closes the call: the statistics of the API, the audit entry and the trace event.
fn close(call: &Call, head: Head, received: &Tally, sent: &Tally) {
    let ttfb = sent.first().map_or(head.ready_after, |first| head.ready_after + first);
    let ended = Ended {
        started: call.started,
        status: head.status,
        ttfb,
        header_bytes: head.header_bytes,
        in_bytes: received.bytes(),
        out_bytes: sent.bytes(),
    };
    if let Some(tracked) = call.tracked() {
        stats::finish(call.state, &tracked.api, &tracked.stat_bucket, &ended);
    }
    if call.shim.Method == "OPTIONS" {
        return; // a CORS preflight is answered by the CORS layer; the old chain did not audit or trace it either
    }
    audit::log(call, &head.headers, &ended);
    trace::publish(call, &head.headers, &ended);
}

/// The headers every reply of the S3 surface carries: the request id, the host id of the node, the server name. (The
/// security headers are set by the `SetResponseHeaderLayer`s of the stack.)
fn identify(h: &mut HeaderMap, call: &Call) {
    put(h, "x-amz-request-id", &call.id);
    put(h, "server", SrvStoreName);
    put(h, "x-s3lite-front", "s3s"); // hybrid phase only: tells a request served by s3s from one of the old router
    let host_id = call.state.rt.local_node_name_hex.read().clone();
    if !host_id.is_empty() {
        put(h, "x-amz-id-2", &host_id);
    }
}

fn put(h: &mut HeaderMap, name: &'static str, value: &str) {
    if let Ok(v) = HeaderValue::from_str(value) {
        h.insert(HeaderName::from_static(name), v);
    }
}
