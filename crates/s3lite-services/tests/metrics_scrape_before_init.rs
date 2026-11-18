//! The v2 scrape sources are built when the router is registered, which can be before `init_metrics_v2` /
//! `init_metrics_resource` filled the collector slots of the telemetry. They used to `unwrap()` the slot at build time
//! (a panic at registration); now the first scrape that finds its collector serves it and an earlier scrape is
//! answered 503 ServerNotInitialized.
use s3lite_services::cmd::*;

fn fresh() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

#[test]
fn sources_built_before_the_collectors_exist_answer_503_instead_of_panicking() {
    let st = fresh();
    let sources = [
        metrics_server_handler(&st.tele),
        metrics_bucket_handler(&st.tele),
        metrics_node_handler(&st.tele),
        metrics_resource_handler(&st.tele),
    ];
    for src in sources.iter() {
        let err = s3lite_rt::block_on(src.scrape()).expect_err("no collector yet");
        assert_eq!(err.http_status_code, 503, "{}", src.func_name);
        assert_eq!(err.code, "XMinioServerNotInitialized", "{}", src.func_name);
    }
}
