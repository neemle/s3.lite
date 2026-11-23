//! The trace layer of the REST surfaces: the byte counters of the internode statistics and the trace event of a call, with the
//! name of the node as a peer reads it.
use crate::admin_types;
use crate::cmd::rest_kit;
use crate::cmd::rest_kit::trace::named;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_services::cmd::{
    AppState, AuthPorts, DataUsageCacheIO, IamStoreSlots, LifecycleSysHandle, TierLookup, event,
    host, http_stats,
};
use s3lite_types::prelude::{Error, Result};
use s3lite_xl_storage::host::XlStorageHost;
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
use axum::body::Body;
use axum::response::Response;
use bytes::Bytes;
use http::{Request, Version};
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::task::{Context, Poll};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

fn fresh() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

/// A body of one data frame and one trailer frame.
struct WithTrailers(u8);

impl hyper::body::Body for WithTrailers {
    type Data = Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Result<hyper::body::Frame<Bytes>, Self::Error>>> {
        self.0 += 1;
        match self.0 {
            1 => Poll::Ready(Some(Ok(hyper::body::Frame::data(Bytes::from_static(b"payload"))))),
            2 => Poll::Ready(Some(Ok(hyper::body::Frame::trailers(http::HeaderMap::new())))),
            _ => Poll::Ready(None),
        }
    }
}

fn router(app: &'static AppState, internode: bool) -> axum::Router {
    let named = |request: axum::extract::Request| async move {
        let _ = axum::body::to_bytes(request.into_body(), 1 << 20).await;
        rest_kit::named("test.Named", Response::new(Body::from(vec![b'x'; 300])))
    };
    let anonymous = || async { Response::new(Body::from("anonymous")) };
    let trailing = || async { Response::new(Body::new(WithTrailers(0))) };
    axum::Router::new()
        .route("/named", axum::routing::any(named))
        .route("/anonymous", axum::routing::any(anonymous))
        .route("/trailing", axum::routing::any(trailing))
        .layer(axum::middleware::from_fn_with_state(rest_kit::TraceCfg { app, internode }, rest_kit::trace_layer))
}

struct Watcher {
    events: mpsc::Receiver<admin_types::TraceInfo>,
    leave: CancellationToken,
}

fn watch(app: &AppState) -> Watcher {
    let (sender, events) = mpsc::channel(8);
    let leave = CancellationToken::new();
    app.tele.trace.subscribe(admin_types::TRACE_INTERNAL, sender, leave.clone(), None).expect("a subscriber");
    Watcher { events, leave }
}

async fn send(router: &axum::Router, request: Request<Body>) -> Bytes {
    let response = router.clone().oneshot(request).await.unwrap();
    axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap()
}

fn request(path: &str, host: &str, version: Version) -> http::request::Builder {
    Request::builder().uri(path).version(version).header("host", host)
}

#[tokio::test]
async fn a_call_of_the_internode_surface_is_counted_and_traced_under_the_name_of_its_operation() {
    let app = fresh();
    let mut watcher = watch(app);
    let router = router(app, true);
    let mut with_peer = request("/named?LDAPPassword=secret&other=1", "node.example:443", Version::HTTP_11).method("POST").body(Body::from("12345")).unwrap();
    let mut meta = ConnMeta::detached();
    meta.remote = "10.0.0.7:5555".to_string();
    with_peer.extensions_mut().insert(meta);
    assert_eq!(send(&router, with_peer).await.len(), 300);

    let event = watcher.events.recv().await.expect("a trace event");
    assert_eq!((event.func_name.as_str(), event.trace_type), ("test.Named", admin_types::TRACE_INTERNAL));
    assert_eq!((event.node_name.as_str(), event.path.as_str()), ("node.example", "/named"), "the default port of the scheme is not part of the name");
    let http_stats = event.http.expect("the HTTP part");
    assert_eq!((http_stats.req_info.method.as_str(), http_stats.req_info.proto.as_str(), http_stats.req_info.client.as_str()), ("POST", "HTTP/1.1", "10.0.0.7:5555"));
    assert!(!http_stats.req_info.raw_query.contains("secret") && http_stats.req_info.raw_query.contains("other=1"), "{}", http_stats.req_info.raw_query);
    assert_eq!(http_stats.resp_info.status_code, 200);
    assert_eq!(http_stats.call_stats.output_bytes, 300);
    assert!(http_stats.call_stats.input_bytes >= 5, "the body and the headers are counted");
    assert_eq!(app.tele.conn_stats.internode_input_bytes.load(Ordering::SeqCst), 5);
    assert_eq!(app.tele.conn_stats.internode_output_bytes.load(Ordering::SeqCst), 300);
    watcher.leave.cancel();
}

#[tokio::test]
async fn a_call_without_an_operation_name_is_traced_as_unknown_and_a_surface_that_is_not_internode_counts_nothing() {
    let app = fresh();
    let mut watcher = watch(app);
    let router = router(app, false);
    for (version, proto) in [(Version::HTTP_10, "HTTP/1.0"), (Version::HTTP_2, "HTTP/2.0"), (Version::HTTP_11, "HTTP/1.1")] {
        assert_eq!(send(&router, request("/anonymous", "", version).body(Body::empty()).unwrap()).await, "anonymous");
        let event = watcher.events.recv().await.expect("a trace event");
        assert_eq!(event.func_name, "<unknown>");
        assert_eq!(event.http.expect("the HTTP part").req_info.proto, proto);
    }
    assert_eq!(app.tele.conn_stats.internode_output_bytes.load(Ordering::SeqCst), 0);
    watcher.leave.cancel();
}

#[tokio::test]
async fn the_name_of_the_node_is_its_host_unless_the_node_is_distributed() {
    let app = fresh();
    let mut watcher = watch(app);
    let router = router(app, true);
    let mut names = Vec::new();
    for host in ["plain:9000", "name-without-port", "[::1]:80", "a:b:443", "[::1:80"] {
        send(&router, request("/anonymous", host, Version::HTTP_11).body(Body::empty()).unwrap()).await;
        names.push(watcher.events.recv().await.expect("a trace event").node_name);
    }
    assert_eq!(names, ["plain:9000", "name-without-port", "::1", "a:b:443", "[::1:80"]);
    app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    *app.cells.rt.local_node_name.write() = "node-1.cluster:80".to_string();
    send(&router, request("/anonymous", "other:9000", Version::HTTP_11).body(Body::empty()).unwrap()).await;
    assert_eq!(watcher.events.recv().await.expect("a trace event").node_name, "node-1.cluster", "a node of a cluster names itself");
    watcher.leave.cancel();
}

#[tokio::test]
async fn a_reply_with_trailers_is_counted_by_its_data_only_and_a_watcher_that_left_misses_the_event() {
    let app = fresh();
    let router = router(app, true);
    assert_eq!(send(&router, request("/trailing", "node", Version::HTTP_11).body(Body::empty()).unwrap()).await, "payload");
    assert_eq!(app.tele.conn_stats.internode_output_bytes.load(Ordering::SeqCst), 7);

    let mut watcher = watch(app);
    let leave = watcher.leave.clone();
    let slow = axum::Router::new().route("/leaves", axum::routing::any(move || {
        let leave = leave.clone();
        let app = app;
        async move {
            leave.cancel();
            while app.tele.trace.num_subscribers(admin_types::TRACE_INTERNAL) > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            Response::new(Body::from("late"))
        }
    })).layer(axum::middleware::from_fn_with_state(rest_kit::TraceCfg { app, internode: false }, rest_kit::trace_layer));
    assert_eq!(send(&slow, request("/leaves", "node", Version::HTTP_11).body(Body::empty()).unwrap()).await, "late");
    assert!(watcher.events.recv().await.is_none(), "nobody was left to publish to");
}
