//! A caller whose deadline has passed opens nothing through a subroute.
use crate::subroute_assert::two_nodes;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::{StreamHandler, StreamHandlerFn, HANDLER_TEST2};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_expired_context_opens_no_stream_through_a_subroute() {
    let (grid, local, remote, connection) = two_nodes().await;
    let stream: StreamHandlerFn = Arc::new(|_ctx: Ctx, _payload: Vec<u8>, _out: mpsc::Sender<Vec<u8>>| Box::pin(async { None }));
    for manager in [&local, &remote] {
        let handler = StreamHandler { handle: stream.clone(), subroute: "drive1".to_string(), out_capacity: 1 };
        manager.register_streaming_handler(HANDLER_TEST2, handler).unwrap();
    }
    let drive = connection.subroute("drive1").unwrap();
    let expired = Ctx::background().with_timeout(Duration::ZERO);
    let error = drive.new_stream(expired, HANDLER_TEST2, b"x").await.err().unwrap();
    assert_eq!(error.to_string(), "context deadline exceeded");
    grid.cleanup();
}
