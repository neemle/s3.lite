//! The trace layer of the REST surfaces: byte counters for the internode statistics and the trace events that
//! the trace stream shows (call type `internal`). The handler names its operation with [`named`].
use crate::cmd::serve;
use s3lite_config::internal::config;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_services::cmd::{
    AppState, AuthPorts, BucketMetadataRegistry, DataUsageCacheIO, LifecycleSysHandle,
    PoolDecommissionControl, done, host, redact_ldap_pwd, tele,
};
use s3lite_types::prelude::Error;
use s3lite_xl_storage::host::XlStorageHost;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::internal::http::ConnMeta;
use crate::admin_types;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use hyper::body::{Frame, SizeHint};
use s3lite_time::Timestamp;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};
use std::time::Instant;

/// Marks a reply with the name of the operation that produced it (`storageR.ReadFile`, ...).
#[derive(Clone, Copy)]
pub struct OpName(pub &'static str);

/// The reply with its operation name; the trace layer reads it.
pub fn named(name: &'static str, mut resp: Response) -> Response {
    resp.extensions_mut().insert(OpName(name));
    resp
}

/// What the layer needs to know.
#[derive(Clone, Copy)]
pub struct TraceCfg {
    pub app: &'static AppState,
    /// Count the bytes into the internode traffic statistics.
    pub internode: bool,
}

type Done = Box<dyn FnOnce() + Send>;

/// A body that counts what passes through it and calls `done` once, when it ends or is dropped.
struct CountBody {
    inner: Body,
    count: Arc<AtomicU64>,
    done: Option<Done>,
}

impl CountBody {
    fn wrap(inner: Body, count: Arc<AtomicU64>, done: Option<Done>) -> Body {
        Body::new(CountBody { inner, count, done })
    }

    fn finish(&mut self) {
        if let Some(done) = self.done.take() {
            done();
        }
    }
}

impl hyper::body::Body for CountBody {
    type Data = bytes::Bytes;
    type Error = axum::Error;

    fn poll_frame(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<std::result::Result<Frame<bytes::Bytes>, axum::Error>>> {
        let polled = Pin::new(&mut self.inner).poll_frame(cx);
        match &polled {
            Poll::Ready(Some(Ok(frame))) => {
                if let Some(data) = frame.data_ref() {
                    self.count.fetch_add(data.len() as u64, Ordering::Relaxed);
                }
            }
            Poll::Ready(None | Some(Err(_))) => self.finish(),
            Poll::Pending => {}
        }
        polled
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }
}

impl Drop for CountBody {
    fn drop(&mut self) {
        self.finish();
    }
}

/// What is known of a request when its reply starts.
struct Call {
    cfg: TraceCfg,
    start: Timestamp,
    clock: Instant,
    method: String,
    path: String,
    raw_query: String,
    proto: &'static str,
    host: String,
    client: String,
    req_headers: ::http::HeaderMap,
    traced: bool,
}

/// How a finished reply counts: operation, status and the bytes that went through.
struct Outcome {
    op: &'static str,
    status: u16,
    headers: ::http::HeaderMap,
    in_bytes: u64,
    out_bytes: u64,
    ttfb: Duration,
}

fn proto_name(version: ::http::Version) -> &'static str {
    match version {
        ::http::Version::HTTP_10 => "HTTP/1.0",
        ::http::Version::HTTP_2 => "HTTP/2.0",
        _ => "HTTP/1.1",
    }
}

impl Call {
    fn begin(config: TraceCfg, req: &Request) -> Call {
        let traced = config.app.tele.trace.num_subscribers(admin_types::TRACE_INTERNAL) > 0;
        let uri = req.uri();
        Call {
            cfg: config,
            start: Timestamp::now(),
            clock: Instant::now(),
            method: req.method().to_string(),
            path: uri.path().to_string(),
            raw_query: uri.query().map(redact_ldap_pwd).unwrap_or_default(),
            proto: proto_name(req.version()),
            host: req.headers().get(::http::header::HOST).and_then(|value| value.to_str().ok()).unwrap_or_default().to_string(),
            client: req.extensions().get::<ConnMeta>().map(|meta| meta.remote.clone()).unwrap_or_default(),
            req_headers: if traced { req.headers().clone() } else { ::http::HeaderMap::new() },
            traced,
        }
    }

    fn node_name(&self) -> String {
        let app = self.cfg.app;
        let name = if app.host_ports().node.is_dist_erasure() { app.host_ports().node.local_node_name() } else { self.host.clone() };
        match name.rsplit_once(':') {
            Some((host, "443" | "80")) if !host.contains(':') || (host.starts_with('[') && host.ends_with(']')) => {
                host.trim_start_matches('[').trim_end_matches(']').to_string()
            }
            _ => name,
        }
    }

    /// Called when the reply is complete: the statistics and the trace event.
    fn finish(self, outcome: Outcome) {
        let tele = &self.cfg.app.tele;
        if self.cfg.internode {
            tele.conn_stats.inc_internode_input_bytes(outcome.in_bytes as i64);
            tele.conn_stats.inc_internode_output_bytes(outcome.out_bytes as i64);
        }
        if self.traced && tele.trace.num_subscribers(admin_types::TRACE_INTERNAL) > 0 {
            tele.trace.publish(self.trace_info(outcome));
        }
    }

    fn trace_info(self, outcome: Outcome) -> admin_types::TraceInfo {
        let latency = self.clock.elapsed();
        let req_headers = self.req_headers.clone();
        let input = outcome.in_bytes as isize + req_headers.iter().map(|(k, value)| (k.as_str().len() + value.len()) as isize).sum::<isize>();
        let stats = admin_types::TraceCallStats { latency: latency, input_bytes: input, output_bytes: outcome.out_bytes as isize, time_to_first_byte: outcome.ttfb };
        admin_types::TraceInfo {
            trace_type: admin_types::TRACE_INTERNAL,
            func_name: if outcome.op.is_empty() { "<unknown>" } else { outcome.op }.to_string(),
            node_name: self.node_name(),
            time: self.start,
            duration: latency,
            path: self.path.clone(),
            bytes: input as i64 + outcome.out_bytes as i64,
            http: Some(admin_types::TraceHTTPStats { req_info: self.request_info(req_headers), resp_info: response_info(&outcome), call_stats: stats }),
            ..Default::default()
        }
    }

    fn request_info(self, headers: ::http::HeaderMap) -> admin_types::TraceRequestInfo {
        admin_types::TraceRequestInfo {
            time: self.start,
            proto: self.proto.to_string(),
            method: self.method,
            raw_query: self.raw_query,
            client: self.client,
            headers: headers,
            path: self.path,
            ..Default::default()
        }
    }
}

fn response_info(outcome: &Outcome) -> admin_types::TraceResponseInfo {
    admin_types::TraceResponseInfo { time: Timestamp::now(), headers: outcome.headers.clone(), status_code: i32::from(outcome.status), ..Default::default() }
}

/// The layer: `Router::layer(axum::middleware::from_fn_with_state(cfg, trace_layer))`.
pub async fn trace_layer(State(config): State<TraceCfg>, req: Request, next: Next) -> Response {
    traced(config, req, |req| next.run(req)).await
}

/// Runs `serve` on the request with the byte counters and the trace event of the layer.
pub(crate) async fn traced<F, Fut>(config: TraceCfg, req: Request, serve: F) -> Response
where
    F: FnOnce(Request) -> Fut,
    Fut: std::future::Future<Output = Response>,
{
    let call = Call::begin(config, &req);
    let in_bytes = Arc::new(AtomicU64::new(0));
    let (parts, body) = req.into_parts();
    let req = Request::from_parts(parts, CountBody::wrap(body, in_bytes.clone(), None));
    let resp = serve(req).await;
    let ttfb = call.clock.elapsed();
    let op = resp.extensions().get::<OpName>().map_or("", |outcome| outcome.0);
    let headers = if call.traced { resp.headers().clone() } else { ::http::HeaderMap::new() };
    let status = resp.status().as_u16();
    let out_bytes = Arc::new(AtomicU64::new(0));
    let out = out_bytes.clone();
    let done: Done = Box::new(move || {
        let (in_bytes, out_bytes) = (in_bytes.load(Ordering::Relaxed), out.load(Ordering::Relaxed));
        call.finish(Outcome { op, status, headers, in_bytes, out_bytes, ttfb });
    });
    let (parts, body) = resp.into_parts();
    Response::from_parts(parts, CountBody::wrap(body, out_bytes, Some(done)))
}
