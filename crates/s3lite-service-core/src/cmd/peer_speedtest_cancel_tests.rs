use super::*;
use s3lite_kernel::domain::kernel::net::must_parse_host;
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper};
use std::time::Duration;
use tokio::sync::Notify;

#[derive(Default)]
struct WaitingBenchmark {
    request_started: Notify,
}

#[async_trait::async_trait]
impl RoundTripper for WaitingBenchmark {
    async fn round_trip_streaming(&self, request: ::http::Request<ReqBody>) -> Result<::http::Response<ReqBody>> {
        assert!(request.uri().path().ends_with(PEER_REST_METHOD_SPEED_TEST));
        self.request_started.notify_one();
        std::future::pending().await
    }
}

#[tokio::test(start_paused = true)]
async fn cancelling_a_peer_speed_test_releases_its_pending_http_request() {
    let app = Box::leak(Box::new(AppState::new()));
    let transport = Arc::new(WaitingBenchmark::default());
    app.infra.internode_transport.svc_set(Some(transport.clone()));
    let address = must_parse_host("west.example.test:9000");
    let peer = new_peer_rest_client(&address, "http://west.example.test:9000", rpc_host_of(app));
    let ctx = grid::Ctx::default().child();
    let options = SpeedTestOpts {
        bucket_name: "benchmark".into(),
        concurrency: 1,
        object_size: 1024,
        duration: Duration::from_secs(30),
        ..Default::default()
    };
    let (waited, ()) = tokio::join!(
        tokio::time::timeout(Duration::from_secs(5), peer.speed_test(&ctx, options)),
        async {
            transport.request_started.notified().await;
            ctx.cancel();
        }
    );
    let error = waited.expect("cancellation releases the peer request before an HTTP response arrives").unwrap_err();
    assert!(s3lite_ctx::is_canceled(&error), "{error}");
}
