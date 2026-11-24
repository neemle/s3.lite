use s3lite_grid::internal::grid::*;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

pub(super) fn echo() -> SingleHandlerFn {
    Arc::new(|payload: Vec<u8>| (Some(payload), None))
}

fn fail() -> SingleHandlerFn {
    Arc::new(|payload: Vec<u8>| (None, Some(RemoteErr(String::from_utf8_lossy(&payload).to_string()))))
}

fn register_single(manager: &Manager) {
    manager.register_single_handler(HANDLER_TEST, echo(), &[]).unwrap();
    manager.register_single_handler(HANDLER_TEST2, fail(), &[]).unwrap();
}

async fn send_numbered_responses(payload: Vec<u8>, response: mpsc::Sender<Vec<u8>>) -> Option<RemoteErr> {
    for n in 0..=10 {
        let mut test_payload = payload.clone();
        test_payload.extend_from_slice(n.to_string().as_bytes());
        if response.send(test_payload).await.is_err() {
            break;
        }
    }
    None
}

// handlerTest: answers with the initial payload followed by 0..=10. handlerTest2: fails at once with the payload.
fn register_streams(manager: &Manager) {
    let stream_handler_fn: StreamHandlerFn = Arc::new(|_ctx: Ctx, payload: Vec<u8>, response: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(send_numbered_responses(payload, response))
    });
    manager.register_streaming_handler(HANDLER_TEST, StreamHandler { handle: stream_handler_fn, subroute: String::new(), out_capacity: 1 }).unwrap();
    let h2: StreamHandlerFn = Arc::new(|_ctx: Ctx, payload: Vec<u8>, _resp: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(async move { Some(RemoteErr(String::from_utf8_lossy(&payload).to_string())) })
    });
    manager.register_streaming_handler(HANDLER_TEST2, StreamHandler { handle: h2, subroute: String::new(), out_capacity: 1 }).unwrap();
}

async fn eventually(what: &str, timeout: Duration, mut f: impl FnMut() -> bool) {
    let start = tokio::time::Instant::now();
    while !f() {
        if start.elapsed() > timeout {
            panic!("timed out waiting for: {what}");
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn assert_no_active(connection: &Connection) {
    assert_eq!(connection.outgoing.size(), 0, "{}: outgoing muxes left", connection.string());
    assert_eq!(connection.in_stream.size(), 0, "{}: incoming muxes left", connection.string());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn single_roundtrip_both_directions() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    register_single(&local);
    register_single(&remote);
    let to_remote = local.connection(&grid.hosts[1]).unwrap();
    let to_local = remote.connection(&grid.hosts[0]).unwrap();
    to_remote.wait_for_connect(Ctx::background()).await.unwrap();
    to_local.wait_for_connect(Ctx::background()).await.unwrap();

    // 1: echo, in both directions (one of the two sides dialled, both use the same websocket)
    for conn in [&to_remote, &to_local] {
        let response = conn.request(Ctx::background(), HANDLER_TEST, b"Hello Grid World!").await.unwrap();
        assert_eq!(response, b"Hello Grid World!");
    }

    // 2: the remote handler's error comes back as a RemoteErr with the same text
    let error = to_remote.request(Ctx::background(), HANDLER_TEST2, b"Hello Grid World!").await.unwrap_err();
    assert_eq!(is_remote_err(&error), Some(RemoteErr("Hello Grid World!".to_string())), "{error}");

    // 3: empty payload stays empty (FlagPayloadIsZero), 1 MiB payload is one websocket message
    let response = to_remote.request(Ctx::background(), HANDLER_TEST, b"").await.unwrap();
    assert!(response.is_empty());
    let huge = vec![b'?'; 1 << 20];
    let response = to_remote.request(Ctx::background(), HANDLER_TEST, &huge).await.unwrap();
    assert_eq!(response.len(), huge.len());
    assert!(response == huge);

    // 4: the request has no registered handler on the far side
    let unregistered = HandlerID(HANDLER_TEST.0 - 1);
    let error = to_remote.request(Ctx::background(), unregistered, b"x").await.unwrap_err();
    assert!(error.to_string().contains("Invalid Handler for type"), "{}", error);

    assert_no_active(&to_remote);
    assert_no_active(&to_local);
    grid.cleanup();
}

// 64 concurrent requests on one websocket: all answered, each with its own mux id; returns how many succeeded
async fn run_concurrent_requests(conn: &Arc<Connection>) -> usize {
    let n = Arc::new(AtomicUsize::new(0));
    let mut tasks = vec![];
    for i in 0..64 {
        let conn = conn.clone();
        let n = n.clone();
        tasks.push(tokio::spawn(async move {
            let payload = format!("concurrent {i}");
            let request = conn.request(Ctx::background(), HANDLER_TEST, payload.as_bytes()).await.unwrap();
            assert_eq!(request, payload.as_bytes());
            n.fetch_add(1, Ordering::SeqCst);
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }
    n.load(Ordering::SeqCst)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mux_ids_are_sequential_and_released() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    register_single(&local);
    register_single(&remote);
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();

    let start = conn.next_id.load(Ordering::SeqCst);
    for i in 0..10u64 {
        conn.request(Ctx::background(), HANDLER_TEST, format!("req {i}").as_bytes()).await.unwrap();
        // Connection::newMuxClient hands out NextID+1 for every call; ids are never reused on a connection
        assert_eq!(conn.next_id.load(Ordering::SeqCst), start + i + 1);
        assert_eq!(conn.outgoing.size(), 0);
    }

    assert_eq!(run_concurrent_requests(&conn).await, 64);
    assert_eq!(conn.next_id.load(Ordering::SeqCst), start + 10 + 64);
    eventually("muxes released", Duration::from_secs(2), || conn.outgoing.size() == 0).await;
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_roundtrip_and_error() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    register_streams(&local);
    register_streams(&remote);
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();

    // eleven responses on one mux, then the end of the stream
    let mut stream = conn.new_stream(Ctx::background(), HANDLER_TEST, b"Hello Grid World!").await.unwrap();
    let mut got = vec![];
    stream.results(|bytes| { got.push(bytes); Ok(()) }).await.unwrap();
    let want: Vec<Vec<u8>> = (0..=10).map(|n| format!("Hello Grid World!{n}").into_bytes()).collect();
    assert_eq!(got, want);
    eventually("muxes released", Duration::from_secs(2), || conn.outgoing.size() == 0 && conn.in_stream.size() == 0).await;

    // a callback that fails ends the stream with its own error
    let mut stream = conn.new_stream(Ctx::background(), HANDLER_TEST, b"Hello Grid World!").await.unwrap();
    let mut seen = 0;
    let error = stream.results(|_| { seen += 1; if seen == 3 { Err(anyhow::anyhow!("enough")) } else { Ok(()) } }).await.unwrap_err();
    assert_eq!(error.to_string(), "enough");
    eventually("muxes released", Duration::from_secs(2), || conn.outgoing.size() == 0 && conn.in_stream.size() == 0).await;

    // handler error: the stream ends with the RemoteErr
    let mut stream = conn.new_stream(Ctx::background(), HANDLER_TEST2, b"Hello Grid World! 1").await.unwrap();
    let error = stream.results(|_| Ok(())).await.unwrap_err();
    assert_eq!(is_remote_err(&error), Some(RemoteErr("Hello Grid World! 1".to_string())), "{error}");
    eventually("muxes released", Duration::from_secs(2), || conn.outgoing.size() == 0 && conn.in_stream.size() == 0).await;
    assert_no_active(&grid.managers[1].connection(&grid.hosts[0]).unwrap());
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_cancel_reaches_the_server() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    let (sender, mut receiver) = mpsc::unbounded_channel::<()>();
    let stream_handler_fn: StreamHandlerFn = Arc::new(move |ctx: Ctx, _p: Vec<u8>, _resp: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        let sender = sender.clone();
        Box::pin(async move {
            ctx.cancelled().await;
            let _ = sender.send(());
            None
        })
    });
    for item in [&local, &remote] {
        item.register_streaming_handler(HANDLER_TEST, StreamHandler { handle: stream_handler_fn.clone(), subroute: String::new(), out_capacity: 1 }).unwrap();
    }
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();

    let ctx = Ctx::background().child();
    let mut stream = conn.new_stream(ctx.clone(), HANDLER_TEST, b"x").await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    ctx.cancel();
    tokio::time::timeout(Duration::from_secs(5), receiver.recv()).await.expect("server handler context was not canceled").unwrap();
    let recv = stream.responses.recv().await;
    if let Some(response) = recv { assert!(response.err.is_some()) }
    eventually("muxes released", Duration::from_secs(3), || conn.outgoing.size() == 0 && grid.managers[1].connection(&grid.hosts[0]).unwrap().in_stream.size() == 0).await;
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_deadline_is_enforced() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    let stream_handler_fn: StreamHandlerFn = Arc::new(|ctx: Ctx, _p: Vec<u8>, _resp: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(async move {
            ctx.cancelled().await;
            None
        })
    });
    for item in [&local, &remote] {
        item.register_streaming_handler(HANDLER_TEST, StreamHandler { handle: stream_handler_fn.clone(), subroute: String::new(), out_capacity: 1 }).unwrap();
    }
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();
    let ctx = Ctx::background().with_timeout(Duration::from_millis(500));
    let start = tokio::time::Instant::now();
    let mut stream = conn.new_stream(ctx, HANDLER_TEST, b"x").await.unwrap();
    let mut errs = 0;
    while let Some(recv) = stream.responses.recv().await {
        if recv.err.is_some() {
            errs += 1;
        }
    }
    assert!(start.elapsed() < Duration::from_secs(4), "deadline not enforced: {:?}", start.elapsed());
    assert!(errs <= 1);
    eventually("muxes released", Duration::from_secs(3), || conn.outgoing.size() == 0).await;
    grid.cleanup();
}

// handlerTest blocks until released
pub(super) fn blocking_single_handler(got_tx: mpsc::UnboundedSender<&'static str>) -> SingleHandlerFn {
    Arc::new(move |_p: Vec<u8>| {
        let _ = got_tx.send("single");
        // runs on a runtime thread: poll until the test is over
        std::thread::sleep(Duration::from_millis(1500));
        (None, None)
    })
}

async fn signal_stream_lifetime(ctx: Ctx, got_tx: mpsc::UnboundedSender<&'static str>) -> Option<RemoteErr> {
    let _ = got_tx.send("stream-start");
    ctx.cancelled().await;
    let _ = got_tx.send("stream-canceled");
    None
}

// handlerTest2 (stream) blocks until its context ends
pub(super) fn signalling_stream_handler(got_tx: mpsc::UnboundedSender<&'static str>) -> StreamHandlerFn {
    Arc::new(move |ctx: Ctx, _p: Vec<u8>, _resp: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(signal_stream_lifetime(ctx, got_tx.clone()))
    })
}
