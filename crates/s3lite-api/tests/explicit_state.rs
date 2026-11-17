//! AppState step B, lane 1: the request pipeline reads the telemetry and lifecycle it is given, not the process-wide
//! `app()`. Each test builds its own `AppState` (leaked: the handlers need `&'static`) and checks that the counters
//! of that state move and the counters of the process state do not.
use s3lite_api::cmd::*;
use s3lite_api::vendor::httptest;
use s3lite_api::vendor::net_http as http;
use std::sync::atomic::Ordering;

fn fresh() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn serve(h: &http::HandlerFunc, path: &str) -> u16 {
    let mut w = httptest::NewRecorder();
    let mut r = httptest::NewRequest("GET", path, "");
    s3lite_rt::block_on(h.ServeHTTP(&mut *w, &mut r));
    w.Code as u16
}

fn ok_handler() -> http::HandlerFunc {
    http::HandlerFunc::from_fn(|w: &mut dyn s3lite_api::internal::http::ResponseWriter, _r: &mut http::Request| {
        w.WriteHeader(200);
    })
}

#[test]
fn max_clients_counts_incoming_requests_on_the_given_state() {
    let st = fresh();
    let before = app().tele.http_stats.s3RequestsIncoming.load(Ordering::SeqCst);
    let h = maxClients(st, ok_handler());
    assert_eq!(serve(&h, "/bucket/object"), 200);
    assert_eq!(serve(&h, "/bucket/object"), 200);
    assert_eq!(st.tele.http_stats.s3RequestsIncoming.load(Ordering::SeqCst), 2);
    assert_eq!(app().tele.http_stats.s3RequestsIncoming.load(Ordering::SeqCst), before, "the process state is untouched");
    assert_eq!(st.tele.http_stats.s3RequestsInQueue.load(Ordering::SeqCst), 0, "the queue gauge returns to zero");
}

#[test]
fn request_validity_middleware_counts_rejections_on_the_given_state() {
    let st = fresh();
    let before = app().tele.http_stats.rejectedRequestsInvalid.load(Ordering::SeqCst);
    let h = setRequestValidityMiddleware(st, ok_handler());
    assert_eq!(serve(&h, "/bucket/../object"), 400);
    assert_eq!(st.tele.http_stats.rejectedRequestsInvalid.load(Ordering::SeqCst), 1);
    assert_eq!(app().tele.http_stats.rejectedRequestsInvalid.load(Ordering::SeqCst), before);
}

#[test]
fn service_freeze_gate_is_per_state_and_counted() {
    let (a, b) = (fresh(), fresh());
    a.life.freezeServices();
    a.life.freezeServices();
    assert!(a.life.service_freeze.read().is_some());
    assert!(b.life.service_freeze.read().is_none(), "another state is not frozen");
    assert!(app().life.service_freeze.read().is_none(), "the process state is not frozen");
    a.life.unfreezeServices();
    assert!(a.life.service_freeze.read().is_some(), "one unfreeze of two leaves the gate closed");
    a.life.unfreezeServices();
    assert!(a.life.service_freeze.read().is_none());
    assert_eq!(a.life.service_freeze_cnt.load(Ordering::SeqCst), 0);
}

#[test]
fn generic_middlewares_are_built_over_the_given_telemetry() {
    // The nine middlewares the router has always had, plus the neutral request header aliases.
    assert_eq!(genericMiddlewares(fresh()).len(), 10);
}

#[test]
fn the_whole_router_serves_over_the_given_state() {
    // The full chain (generic middlewares, API router, collectAPIStats, maxClients) built over a fresh state: a request
    // that the validity middleware rejects is counted on that state's telemetry and not on the process state. The request
    // names the `torrent` sub-resource: the router has a route for it (object reads are answered before the router).
    let st = fresh();
    // The metrics routes take their collectors from the telemetry they are given: a fresh state builds its own.
    metrics_v2::init_metrics_v2(st);
    metrics_resource::init_metrics_resource(st);
    let _ = healthMetricsSurfaces(st);
    let before = app().tele.http_stats.rejectedRequestsInvalid.load(Ordering::SeqCst);
    let h = configureServerHandlerFor(st).expect("router");
    let mut w = httptest::NewRecorder();
    let mut r = httptest::NewRequest("GET", "/bucket/../object?torrent", "");
    s3lite_rt::block_on(h.ServeHTTP(&mut *w, &mut r));
    assert_eq!(st.tele.http_stats.rejectedRequestsInvalid.load(Ordering::SeqCst), 1);
    assert_eq!(app().tele.http_stats.rejectedRequestsInvalid.load(Ordering::SeqCst), before);
}
