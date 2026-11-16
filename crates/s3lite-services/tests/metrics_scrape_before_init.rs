//! The v2 scrape handlers are built when the router is registered, which can be before `init_metrics_v2` /
//! `init_metrics_resource` filled the collector slots of the telemetry. They used to `unwrap()` the slot at build time
//! (a panic at registration); now the first scrape that finds its collector builds the gatherer and an earlier scrape is
//! answered 503 ServerNotInitialized.
use s3lite_services::cmd::*;
use s3lite_services::vendor::httptest;

fn fresh() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn scrape(h: &s3lite_services::vendor::net_http::HandlerFunc) -> (u16, String) {
    let mut w = httptest::NewRecorder();
    let mut r = httptest::NewRequest("GET", "/minio/v2/metrics/cluster", "");
    s3lite_rt::block_on(h.ServeHTTP(&mut *w, &mut r));
    (w.Code as u16, String::from_utf8_lossy(w.Body.as_deref().unwrap_or_default()).to_string())
}

#[test]
fn handlers_built_before_the_collectors_exist_answer_503_instead_of_panicking() {
    let st = fresh();
    let handlers = [
        metricsServerHandler(&st.tele),
        metricsBucketHandler(&st.tele),
        metricsNodeHandler(&st.tele),
        metricsResourceHandler(&st.tele),
    ];
    for h in handlers.iter() {
        let (code, body) = scrape(h);
        assert_eq!(code, 503, "{body}");
        assert!(body.contains("XMinioServerNotInitialized"), "{body}");
    }
}

#[test]
fn a_handler_built_early_serves_once_the_collector_is_installed() {
    let st = fresh();
    let h = metricsServerHandler(&st.tele);
    assert_eq!(scrape(&h).0, 503);
    metrics_v2::init_metrics_v2(&st.tele);
    let (code, body) = scrape(&h);
    assert_eq!(code, 200, "{body}");
    assert_eq!(scrape(&h).0, 200, "the gatherer is cached");
}
