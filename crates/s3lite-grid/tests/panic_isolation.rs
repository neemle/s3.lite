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
    m.RegisterSingleHandler(handlerTest, single, &[]).unwrap();
    let stream: StreamHandlerFn = Arc::new(|_ctx: Ctx, payload: Vec<u8>, _in: Option<mpsc::Receiver<Vec<u8>>>, resp: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(async move {
            if payload == b"panic" {
                panic!("boom: grid stream handler");
            }
            let _ = resp.send(payload).await;
            None
        })
    });
    m.RegisterStreamingHandler(handlerTest2, StreamHandler { Handle: stream, Subroute: String::new(), OutCapacity: 1, InCapacity: 1 }).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn grid_handler_panics_are_answered_and_the_grid_keeps_serving() {
    let grid = SetupTestGrid(2).await.unwrap();
    let (local, remote) = (grid.Managers[0].clone(), grid.Managers[1].clone());
    register_panicking(&local);
    register_panicking(&remote);
    let conn = local.Connection(&grid.Hosts[1]).unwrap();
    conn.WaitForConnect(Ctx::background()).await.unwrap();
    for _ in 0..3 {
        let err = conn.Request(Ctx::background(), handlerTest, b"panic").await.unwrap_err();
        assert!(err.to_string().contains("panic"), "{}", err);
        let ok = conn.Request(Ctx::background(), handlerTest, b"still alive").await.unwrap();
        assert_eq!(ok, b"still alive");
    }
    // a streaming handler that panics: the stream ends with an error, the connection stays up
    for _ in 0..2 {
        let mut stream = conn.NewStream(Ctx::background(), handlerTest2, b"panic").await.unwrap();
        let mut res = stream.responses.recv().await.unwrap();
        let err = res.Err.take().expect("error response");
        assert!(err.to_string().contains("panic"), "{}", err);
        let mut stream = conn.NewStream(Ctx::background(), handlerTest2, b"fine").await.unwrap();
        let res = stream.responses.recv().await.unwrap();
        assert_eq!(res.Msg.unwrap(), b"fine");
    }
    let ok = conn.Request(Ctx::background(), handlerTest, b"after streams").await.unwrap();
    assert_eq!(ok, b"after streams");
    grid.Cleanup();
}
