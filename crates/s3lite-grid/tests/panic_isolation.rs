//! A panicking grid handler must not take the node down (DOS-79, grid half of the former tests/panic_isolation.rs).
//!
//! Go recovers a handler panic: the call is answered with an error and the connection keeps serving. These tests run a
//! real two-node grid over TCP (`SetupTestGrid`), register single and stream handlers that panic on request, and
//! require that the caller sees the panic as an error answer and that later calls on the same connection still work.
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::*;
use std::sync::Arc;
use tokio::sync::mpsc;

fn register_panicking(m: &Manager) {
    let single: SingleHandlerFn = Arc::new(|payload: Vec<u8>| {
        if payload == b"panic" {
            panic!("boom: grid single handler");
        }
        (Some(payload), None)
    });
    m.register_single_handler(HANDLER_TEST, single, &[]).unwrap();
    let stream: StreamHandlerFn = Arc::new(|_ctx: Ctx, payload: Vec<u8>, _in: Option<mpsc::Receiver<Vec<u8>>>, response: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(async move {
            if payload == b"panic" {
                panic!("boom: grid stream handler");
            }
            let _ = response.send(payload).await;
            None
        })
    });
    m.register_streaming_handler(HANDLER_TEST2, StreamHandler { handle: stream, subroute: String::new(), out_capacity: 1, in_capacity: 1 }).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn grid_handler_panics_are_answered_and_the_grid_keeps_serving() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    register_panicking(&local);
    register_panicking(&remote);
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();
    for _ in 0..3 {
        let error = conn.request(Ctx::background(), HANDLER_TEST, b"panic").await.unwrap_err();
        assert!(error.to_string().contains("panic"), "{}", error);
        let ok = conn.request(Ctx::background(), HANDLER_TEST, b"still alive").await.unwrap();
        assert_eq!(ok, b"still alive");
    }
    // a streaming handler that panics: the stream ends with an error, the connection stays up
    for _ in 0..2 {
        let mut stream = conn.new_stream(Ctx::background(), HANDLER_TEST2, b"panic").await.unwrap();
        let mut res = stream.responses.recv().await.unwrap();
        let error = res.err.take().expect("error response");
        assert!(error.to_string().contains("panic"), "{}", error);
        let mut stream = conn.new_stream(Ctx::background(), HANDLER_TEST2, b"fine").await.unwrap();
        let res = stream.responses.recv().await.unwrap();
        assert_eq!(res.msg.unwrap(), b"fine");
    }
    let ok = conn.request(Ctx::background(), HANDLER_TEST, b"after streams").await.unwrap();
    assert_eq!(ok, b"after streams");
    grid.cleanup();
}
