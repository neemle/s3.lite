use crate::internal::grid::*;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use crate::handlers_tests::text::Text;
use crate::handlers_tests::unwritable::Unwritable;
use crate::handlers_tests::named_rounds_serve::NamedRoundsServe;

fn text_handler() -> SingleHandler<Text, Text> {
    new_single_handler::<Text, Text>(HANDLER_TEST, Arc::new(Text::default), Arc::new(Text::default))
}

pub(super) async fn two_nodes() -> (TestGrid, Arc<Manager>, Arc<Manager>, Arc<Connection>) {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    let connection = local.connection(&grid.hosts[1]).unwrap();
    (grid, local, remote, connection)
}

fn register_greeter(handler: &SingleHandler<Text, Text>, remote: &Manager) {
    handler
        .register_handler(
            remote,
            Arc::new(|request: &mut Text| match request.0.as_str() {
                "fail" => (Text::default(), Some(RemoteErr("handler said no".to_string()))),
                other => (Text(format!("hello {other}")), None),
            }),
            &[],
        )
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_typed_call_carries_values_both_ways_and_reports_what_goes_wrong() {
    let (grid, _local, remote, connection) = two_nodes().await;
    let handler = text_handler();
    register_greeter(&handler, &remote);

    let reply = handler.call(Ctx::background(), Some(&*connection), Text("grid".into())).await.unwrap();
    assert_eq!(reply, Text("hello grid".into()));
    handler.put_response(reply);
    // what was recycled comes back (the server recycled the request, the caller the response)
    assert_eq!(handler.new_response(), Text("hello grid".into()));
    assert_eq!(handler.new_request(), Text("grid".into()));

    let error = handler.call(Ctx::background(), Some(&*connection), Text("fail".into())).await.unwrap_err();
    assert_eq!(is_remote_err(&error), Some(RemoteErr("handler said no".to_string())));

    // a request that cannot be written
    let broken = new_single_handler::<Unwritable, Text>(HANDLER_TEST, Arc::new(Unwritable::default), Arc::new(Text::default));
    let error = broken.call(Ctx::background(), Some(&*connection), Unwritable).await.unwrap_err();
    assert_eq!(error.to_string(), "cannot be written");

    // the connection is down: no requester
    let error = handler.call(Ctx::background(), None, Text("x".into())).await.unwrap_err();
    assert_eq!(error.to_string(), ERR_DISCONNECTED.to_string());
    let lenient = text_handler().ignore_nil_conn().ignore_nil_conn();
    assert_eq!(lenient.call(Ctx::background(), None, Text("x".into())).await.unwrap(), Text::default());

    // the same handler through the sharing and pooling switches
    let shared = text_handler().with_shared_response().allow_call_request_pool(false);
    assert_eq!(shared.call(Ctx::background(), Some(&*connection), Text("again".into())).await.unwrap(), Text("hello again".into()));
    let pooled = text_handler().allow_call_request_pool(true);
    assert_eq!(pooled.call(Ctx::background(), Some(&*connection), Text("pooled".into())).await.unwrap(), Text("hello pooled".into()));
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn typed_handlers_of_recycling_containers_and_plain_types_serve_many_calls() {
    let (grid, _local, remote, connection) = two_nodes().await;
    let handler = new_single_handler::<MSS, MSS>(HANDLER_TEST, Arc::new(new_mss), Arc::new(new_mss));
    handler
        .register_handler(
            &remote,
            Arc::new(|request: &mut MSS| {
                let mut reply = new_mss();
                reply.set("seen", &request.get_value("key"));
                (reply, None)
            }),
            &[],
        )
        .unwrap();
    for round in 0..3 {
        let mut request = new_mss();
        request.set("key", &round.to_string());
        let reply = handler.call(Ctx::background(), Some(&*connection), request).await.unwrap();
        assert_eq!(reply.get_value("seen"), round.to_string());
        handler.put_response(reply);
    }

    // URLValues and Bytes requests are traced differently from other types; they travel the same
    let values = new_single_handler::<URLValues, Bytes>(HANDLER_TEST2, Arc::new(new_url_values), Arc::new(new_bytes));
    values
        .register_handler(&remote, Arc::new(|request: &mut URLValues| (new_bytes_with(format!("{}", request.get_all_values().0.len()).into_bytes()), None)), &[])
        .unwrap();
    let reply = values.call(Ctx::background(), Some(&*connection), new_url_values_with([("a".to_string(), vec!["1".to_string()])].into())).await.unwrap();
    assert_eq!(reply.0.as_deref(), Some(&b"1"[..]));
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_that_cannot_read_or_write_its_payloads_answers_with_the_reason() {
    let (grid, _local, remote, connection) = two_nodes().await;
    // reads Text, answers with a response that cannot be written
    let unwritable = new_single_handler::<Text, Unwritable>(HANDLER_TEST, Arc::new(Text::default), Arc::new(Unwritable::default));
    unwritable.register_handler(&remote, Arc::new(|_request: &mut Text| (Unwritable, None)), &[]).unwrap();
    let error = unwritable.call(Ctx::background(), Some(&*connection), Text("x".into())).await.unwrap_err();
    assert_eq!(is_remote_err(&error), Some(RemoteErr("cannot be written".to_string())));
    // the request is not what the handler reads
    let error = connection.request(Ctx::background(), HANDLER_TEST, &[0xc1]).await.unwrap_err();
    assert!(is_remote_err(&error).is_some(), "{error}");

    // the answer is not what the caller reads
    remote.register_single_handler(HANDLER_TEST2, Arc::new(|_payload: Vec<u8>| (Some(vec![0xc1]), None)), &[]).unwrap();
    let caller = new_single_handler::<Text, Text>(HANDLER_TEST2, Arc::new(Text::default), Arc::new(Text::default));
    assert!(caller.call(Ctx::background(), Some(&*connection), Text("x".into())).await.is_err());
    grid.cleanup();
}

fn register_subroute_handlers(local: &Manager, remote: &Manager) {
    for (manager, name) in [(remote, "remote")] {
        manager.register_single_handler(HANDLER_TEST, Arc::new(move |payload: Vec<u8>| (Some([name.as_bytes(), b":", b"drive1:", &payload].concat()), None)), &["drive1"]).unwrap();
        manager.register_single_handler(HANDLER_TEST, Arc::new(move |payload: Vec<u8>| (Some([name.as_bytes(), b":drive1/disk2:", &payload].concat()), None)), &["drive1", "disk2"]).unwrap();
    }
    let stream: StreamHandlerFn = Arc::new(|_ctx: Ctx, payload: Vec<u8>, out: mpsc::Sender<Vec<u8>>| Box::pin(async move {
        let _ = out.send(payload).await;
        None
    }));
    for manager in [local, remote] {
        manager.register_streaming_handler(HANDLER_TEST2, StreamHandler { handle: stream.clone(), subroute: "drive1".to_string(), out_capacity: 1 }).unwrap();
    }
}

async fn assert_subroute_serves(drive: &Subroute) {
    assert_eq!(drive.request(Ctx::background(), HANDLER_TEST, b"x").await.unwrap(), b"remote:drive1:x");
    let disk = drive.subroute("disk2");
    assert_eq!(disk.request(Ctx::background(), HANDLER_TEST, b"y").await.unwrap(), b"remote:drive1/disk2:y");
    let mut stream = drive.new_stream(Ctx::background(), HANDLER_TEST2, b"streamed").await.unwrap();
    let mut got = vec![];
    stream.results(|bytes| { got.push(bytes); Ok(()) }).await.unwrap();
    assert_eq!(got, vec![b"streamed".to_vec()]);
}

// through the traits the typed handlers use
async fn assert_typed_call_through_subroute(drive: &Subroute) {
    let handler = text_handler();
    let requester: &dyn Requester = drive;
    let error = handler.call(Ctx::background(), Some(requester), Text("z".into())).await.unwrap_err();
    assert!(!error.to_string().is_empty(), "the answer of the drive1 handler is not a Text");
}

// what a subroute refuses
async fn assert_subroute_refusals(connection: &Arc<Connection>, drive: &Subroute) {
    assert_eq!(drive.request(Ctx::background(), HandlerID(250), b"x").await.unwrap_err().to_string(), MuxProtoError::UnknownHandler.to_string());
    assert_eq!(drive.new_stream(Ctx::background(), HandlerID(250), b"x").await.err().unwrap().to_string(), MuxProtoError::UnknownHandler.to_string());
    let elsewhere = connection.subroute("nowhere").unwrap();
    assert!(elsewhere.request(Ctx::background(), HANDLER_TEST, b"x").await.is_err());
    assert_eq!(elsewhere.new_stream(Ctx::background(), HANDLER_TEST, b"x").await.err().unwrap().to_string(), MuxProtoError::UnknownHandler.to_string());
    let _ = Streamer::new_stream(drive, Ctx::background(), HANDLER_TEST2, b"x").await.unwrap();
}

// after a disconnect the subroute answers "disconnected"
async fn assert_subroute_answers_disconnected(local: &Manager, remote: &Manager, connection: &Connection, drive: &Subroute) {
    remote.debug_msg(DEBUG_SHUTDOWN, &[]);
    local.debug_msg(DEBUG_SHUTDOWN, &[]);
    eventually_not_connected(connection).await;
    assert_eq!(drive.request(Ctx::background(), HANDLER_TEST, b"x").await.unwrap_err().to_string(), ERR_DISCONNECTED.to_string());
    assert_eq!(drive.new_stream(Ctx::background(), HANDLER_TEST2, b"x").await.err().unwrap().to_string(), ERR_DISCONNECTED.to_string());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn subroutes_select_the_handler_and_nest() {
    let (grid, local, remote, connection) = two_nodes().await;
    register_subroute_handlers(&local, &remote);
    let drive = connection.subroute("drive1").unwrap();
    assert_subroute_serves(&drive).await;
    assert_typed_call_through_subroute(&drive).await;
    assert_subroute_refusals(&connection, &drive).await;
    assert_subroute_answers_disconnected(&local, &remote, &connection, &drive).await;
    grid.cleanup();
}

async fn eventually_not_connected(connection: &Connection) {
    for _ in 0..500 {
        if connection.state() != STATE_CONNECTED {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the connection is still up");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_subroute_call_of_an_expired_context_is_refused_at_once() {
    let (grid, _local, remote, connection) = two_nodes().await;
    remote.register_single_handler(HANDLER_TEST, Arc::new(|payload: Vec<u8>| (Some(payload), None)), &["drive1"]).unwrap();
    let drive = connection.subroute("drive1").unwrap();
    let expired = Ctx::background().with_timeout(Duration::ZERO);
    tokio::time::sleep(Duration::from_millis(5)).await;
    let error = drive.request(expired, HANDLER_TEST, b"x").await.unwrap_err();
    assert!(error.to_string().contains("deadline"), "{error}");
    let error = connection.request(Ctx::background().with_timeout(Duration::ZERO), HANDLER_TEST, b"x").await.unwrap_err();
    assert!(error.to_string().contains("deadline"), "{error}");
    grid.cleanup();
}

async fn serve_named_rounds(payload: MSS, out: mpsc::Sender<Text>) -> Option<RemoteErr> {
    for round in 0..3 {
        let _ = out.send(Text(format!("{}-{round}", payload.get_value("name")))).await;
    }
    if payload.get_value("fail").is_empty() { None } else { Some(RemoteErr("stream failed".to_string())) }
}

pub(super) fn named_rounds_server() -> NamedRoundsServe {
    Arc::new(|_ctx: Ctx, payload: MSS, out: mpsc::Sender<Text>| -> futures::future::BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(serve_named_rounds(payload, out))
    })
}

pub(super) async fn assert_stream_results_in_order(handler: &StreamTypeHandler<MSS, Text>, connection: &Connection, request: &MSS) {
    let mut stream = handler.call(Ctx::background(), Some(connection), request.clone()).await.unwrap();
    let mut got = vec![];
    stream.results(|reply| { got.push(reply.0.clone()); handler.put_response(reply); Ok(()) }).await.unwrap();
    assert_eq!(got, vec!["n-0", "n-1", "n-2"]);
}

pub(super) async fn assert_stream_results_async(handler: &StreamTypeHandler<MSS, Text>, connection: &Connection, request: &MSS) {
    let mut stream = handler.call(Ctx::background(), Some(connection), request.clone()).await.unwrap();
    let got = Arc::new(parking_lot::Mutex::new(vec![]));
    let sink = got.clone();
    stream.results_async(move |reply| { let sink = sink.clone(); async move { sink.lock().push(reply.0); Ok(()) } }).await.unwrap();
    assert_eq!(got.lock().len(), 3);
}

pub(super) async fn assert_stream_callback_and_handler_failures(handler: &StreamTypeHandler<MSS, Text>, connection: &Connection, request: &MSS) {
    // a callback that fails
    let mut stream = handler.call(Ctx::background(), Some(connection), request.clone()).await.unwrap();
    let error = stream.results_async(|_| async { Err(anyhow::anyhow!("callback failed")) }).await.unwrap_err();
    assert_eq!(error.to_string(), "callback failed");

    // the handler fails after its responses
    let mut failing = new_mss();
    failing.set("name", "n");
    failing.set("fail", "yes");
    let mut stream = handler.call(Ctx::background(), Some(connection), failing).await.unwrap();
    let error = stream.results(|_| Ok(())).await.unwrap_err();
    assert_eq!(is_remote_err(&error), Some(RemoteErr("stream failed".to_string())));
}
