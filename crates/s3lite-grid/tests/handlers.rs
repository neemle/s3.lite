//! Typed handlers, remote errors, handler ids, subroutes and manager registration over a two node grid.
use s3lite_ctx::Ctx;
use anyhow::anyhow;
use bytes::Bytes;
use s3lite_grid::internal::grid::{
    Connection, DEBUG_SET_CONN_PING_DURATION, DEBUG_SHUTDOWN, DebugArg, ERR_DISCONNECTED,
    HandlerID, MSS, Manager, ManagerOptions, MuxProtoError, NoPayload, OP_PING, ROUTE_PATH,
    STATE_CONNECTED, Subroute, TestGrid, URLValues, connect_ws, connection, dummy_new_token,
    dummy_token_validate, grid, manager, new_bytes, new_bytes_with, new_manager, new_mss,
    new_no_payload, new_url_values, new_url_values_with, setup_test_grid, stream,
};
use s3lite_grid::internal::grid::handlers::{
    HANDLER_INVALID, HANDLER_LAST, HANDLER_LOCK_LOCK, HANDLER_LOCK_R_LOCK,
    HANDLER_RESTORE_CAPABILITY, HANDLER_TEST, HANDLER_TEST2, HANDLER_WALK_DIR, RemoteErr,
    Requester, RoundTripper, SingleHandler, StreamHandler, StreamHandlerFn, StreamTypeHandler,
    Streamer, SubHandlerID, TypedStream, is_remote_err, make_sub_handler_id, new_np_err,
    new_remote_err, new_remote_err_string, new_single_handler, new_stream,
};
use base64::Engine as _;
use s3lite_msgp as msgp;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

// A payload that is one msgp string.
#[derive(Clone, Debug, Default, PartialEq)]
struct Text(String);

impl RoundTripper for Text {
    fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> anyhow::Result<&'a [u8]> {
        let (text, rest) = msgp::read_string_bytes(bytes)?;
        self.0 = text;
        Ok(rest)
    }
    fn marshal_msg(&self, bytes: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        Ok(msgp::append_string(bytes, &self.0))
    }
    fn msgsize(&self) -> usize {
        self.0.len() + 5
    }
}

// A payload that can be read but never written.
#[derive(Clone, Debug, Default, PartialEq)]
struct Unwritable;

impl RoundTripper for Unwritable {
    fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> anyhow::Result<&'a [u8]> {
        Ok(bytes)
    }
    fn marshal_msg(&self, _bytes: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        Err(anyhow::anyhow!("cannot be written"))
    }
    fn msgsize(&self) -> usize {
        0
    }
}

fn text_handler() -> SingleHandler<Text, Text> {
    new_single_handler::<Text, Text>(HANDLER_TEST, Arc::new(Text::default), Arc::new(Text::default))
}

async fn two_nodes() -> (TestGrid, Arc<Manager>, Arc<Manager>, Arc<Connection>) {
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

type NamedRoundsServe = Arc<dyn Fn(Ctx, MSS, mpsc::Sender<Text>) -> futures::future::BoxFuture<'static, Option<RemoteErr>> + Send + Sync>;

async fn serve_named_rounds(payload: MSS, out: mpsc::Sender<Text>) -> Option<RemoteErr> {
    for round in 0..3 {
        let _ = out.send(Text(format!("{}-{round}", payload.get_value("name")))).await;
    }
    if payload.get_value("fail").is_empty() { None } else { Some(RemoteErr("stream failed".to_string())) }
}

fn named_rounds_server() -> NamedRoundsServe {
    Arc::new(|_ctx: Ctx, payload: MSS, out: mpsc::Sender<Text>| -> futures::future::BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(serve_named_rounds(payload, out))
    })
}

async fn assert_stream_results_in_order(handler: &StreamTypeHandler<MSS, Text>, connection: &Connection, request: &MSS) {
    let mut stream = handler.call(Ctx::background(), Some(connection), request.clone()).await.unwrap();
    let mut got = vec![];
    stream.results(|reply| { got.push(reply.0.clone()); handler.put_response(reply); Ok(()) }).await.unwrap();
    assert_eq!(got, vec!["n-0", "n-1", "n-2"]);
}

async fn assert_stream_results_async(handler: &StreamTypeHandler<MSS, Text>, connection: &Connection, request: &MSS) {
    let mut stream = handler.call(Ctx::background(), Some(connection), request.clone()).await.unwrap();
    let got = Arc::new(parking_lot::Mutex::new(vec![]));
    let sink = got.clone();
    stream.results_async(move |reply| { let sink = sink.clone(); async move { sink.lock().push(reply.0); Ok(()) } }).await.unwrap();
    assert_eq!(got.lock().len(), 3);
}

async fn assert_stream_callback_and_handler_failures(handler: &StreamTypeHandler<MSS, Text>, connection: &Connection, request: &MSS) {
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

// no connection, a payload that cannot be written, a stream nobody registered, a payload nobody can read
async fn assert_stream_calls_refused(handler: &StreamTypeHandler<MSS, Text>, connection: &Arc<Connection>, request: &MSS) {
    assert_eq!(handler.call(Ctx::background(), None, request.clone()).await.err().unwrap().to_string(), ERR_DISCONNECTED.to_string());
    let unwritable = new_stream::<Unwritable, Text>(HANDLER_TEST2, Arc::new(Unwritable::default), Arc::new(Text::default));
    assert_eq!(unwritable.call(Ctx::background(), Some(&**connection), Unwritable).await.err().unwrap().to_string(), "cannot be written");
    let mut stream = connection.new_stream(Ctx::background(), HANDLER_TEST, &[0xc1]).await.unwrap();
    let error = stream.results(|_| Ok(())).await.unwrap_err();
    assert!(is_remote_err(&error).is_some(), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn typed_streams_register_call_and_report_what_goes_wrong() {
    let (grid, local, remote, connection) = two_nodes().await;
    let handler = new_stream::<MSS, Text>(HANDLER_TEST, Arc::new(new_mss), Arc::new(Text::default)).with_out_capacity(4);
    let serve = named_rounds_server();
    handler.register(&remote, serve.clone(), &[]).unwrap();
    // the caller needs the registration too: it takes the capacities from its own manager
    handler.register(&local, serve.clone(), &[]).unwrap();

    let mut request = new_mss();
    request.set("name", "n");
    assert_stream_results_in_order(&handler, &connection, &request).await;
    assert_stream_results_async(&handler, &connection, &request).await;
    assert_stream_callback_and_handler_failures(&handler, &connection, &request).await;
    assert_stream_calls_refused(&handler, &connection, &request).await;
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_typed_stream_whose_responses_cannot_be_written_or_read_still_ends() {
    let (grid, local, remote, connection) = two_nodes().await;
    let writing = new_stream::<NoPayload, Unwritable>(HANDLER_TEST, Arc::new(new_no_payload), Arc::new(Unwritable::default)).with_shared_response();
    let serve: Arc<dyn Fn(Ctx, NoPayload, mpsc::Sender<Unwritable>) -> futures::future::BoxFuture<'static, Option<RemoteErr>> + Send + Sync> =
        Arc::new(|_ctx: Ctx, _payload: NoPayload, out: mpsc::Sender<Unwritable>| Box::pin(async move {
            let _ = out.send(Unwritable).await;
            None
        }));
    writing.register(&remote, serve.clone(), &[]).unwrap();
    writing.register(&local, serve, &[]).unwrap();
    // the server sends an empty message for the response it could not write; the caller reads it as the unit value
    let mut stream = writing.call(Ctx::background(), Some(&*connection), NoPayload {}).await.unwrap();
    let mut count = 0;
    stream.results(|_| { count += 1; Ok(()) }).await.unwrap();
    assert_eq!(count, 1);

    // a caller whose response type cannot read what arrives
    let reading = new_stream::<NoPayload, Text>(HANDLER_TEST, Arc::new(new_no_payload), Arc::new(Text::default));
    let mut stream = reading.call(Ctx::background(), Some(&*connection), NoPayload {}).await.unwrap();
    assert!(stream.results(|_| Ok(())).await.is_err());
    let mut stream = reading.call(Ctx::background(), Some(&*connection), NoPayload {}).await.unwrap();
    assert!(stream.results_async(|_| async { Ok(()) }).await.is_err());
    grid.cleanup();
}

type RoundsServe = Arc<dyn Fn(Ctx, NoPayload, mpsc::Sender<Text>) -> futures::future::BoxFuture<'static, Option<RemoteErr>> + Send + Sync>;

async fn produce_rounds(out: mpsc::Sender<Text>, finished: Arc<std::sync::atomic::AtomicBool>) -> Option<RemoteErr> {
    for round in 0..40 {
        let _ = out.send(Text(format!("r{round}"))).await;
    }
    finished.store(true, std::sync::atomic::Ordering::SeqCst);
    None
}

// answers with 40 responses and sets `finished` once it has sent them all
fn rounds_server(finished: &Arc<std::sync::atomic::AtomicBool>) -> RoundsServe {
    let finished = finished.clone();
    Arc::new(move |_ctx: Ctx, _payload: NoPayload, out: mpsc::Sender<Text>| -> futures::future::BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(produce_rounds(out, finished.clone()))
    })
}

async fn slow_count(counter: Arc<std::sync::atomic::AtomicUsize>) -> anyhow::Result<()> {
    tokio::time::sleep(Duration::from_millis(5)).await;
    counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    Ok(())
}

// a consumer that is slower than the server: the end of the stream is known before the last response is taken
async fn assert_slow_consumer_gets_everything(handler: &StreamTypeHandler<NoPayload, Text>, connection: &Connection) {
    let mut stream = handler.call(Ctx::background(), Some(connection), NoPayload {}).await.unwrap();
    let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = count.clone();
    stream.results_async(move |_reply| slow_count(counter.clone())).await.unwrap();
    assert_eq!(count.load(std::sync::atomic::Ordering::SeqCst), 40);
}

// a caller that goes away while the server still has responses: the server is not left blocked on them
async fn assert_leaving_caller_frees_the_server(handler: &StreamTypeHandler<NoPayload, Text>, connection: &Connection, finished: &std::sync::atomic::AtomicBool) -> TypedStream<Text> {
    finished.store(false, std::sync::atomic::Ordering::SeqCst);
    let leaving = Ctx::background().child();
    let stream = handler.call(leaving.clone(), Some(connection), NoPayload {}).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!finished.load(std::sync::atomic::Ordering::SeqCst), "the server waits for a caller that does not take responses");
    leaving.cancel();
    for _ in 0..200 {
        if finished.load(std::sync::atomic::Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(finished.load(std::sync::atomic::Ordering::SeqCst), "the handler finishes once its caller is gone");
    stream
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn typed_streams_end_for_slow_consumers_and_callers_that_leave_and_cannot_start_without_time() {
    let (grid, local, remote, connection) = two_nodes().await;
    let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let handler = new_stream::<NoPayload, Text>(HANDLER_TEST, Arc::new(new_no_payload), Arc::new(Text::default)).with_out_capacity(2);
    let serve = rounds_server(&finished);
    handler.register(&remote, serve.clone(), &[]).unwrap();
    handler.register(&local, serve, &[]).unwrap();

    assert_slow_consumer_gets_everything(&handler, &connection).await;
    let _stream = assert_leaving_caller_frees_the_server(&handler, &connection, &finished).await;

    // a call whose time has run out never starts
    let expired = Ctx::background().with_timeout(Duration::ZERO);
    tokio::time::sleep(Duration::from_millis(5)).await;
    assert!(handler.call(expired, Some(&*connection), NoPayload {}).await.err().unwrap().to_string().contains("deadline"));
    grid.cleanup();
}

fn assert_remote_err_constructors(source: &anyhow::Error) {
    assert_eq!(new_remote_err(None), None);
    assert_eq!(new_remote_err(Some(source)), Some(RemoteErr("boom".to_string())));
    assert_eq!(new_remote_err_string("plain"), Some(RemoteErr("plain".to_string())));
    let (nothing, none) = new_np_err(None);
    assert_eq!((nothing, none), (NoPayload {}, None));
    let (_nothing, some) = new_np_err(Some(source));
    assert_eq!(some, Some(RemoteErr("boom".to_string())));
}

fn assert_remote_err_is(error: &RemoteErr, source: &anyhow::Error) {
    assert!(RemoteErr::is(None, None));
    assert!(!RemoteErr::is(Some(error), None));
    assert!(!RemoteErr::is(None, Some(source)));
    assert!(!RemoteErr::is(Some(error), Some(source)));
    assert!(!RemoteErr::is(Some(error), Some(&anyhow::Error::new(error.clone()))));
}

fn assert_remote_err_found_in_chains(error: RemoteErr, source: &anyhow::Error) {
    assert_eq!(is_remote_err(&anyhow::Error::new(error.clone())), Some(error.clone()));
    assert_eq!(is_remote_err(&anyhow::Error::new(error.clone()).context("while calling")), Some(error));
    assert_eq!(is_remote_err(source), None);
}

#[test]
fn remote_errors_compare_convert_and_are_found_in_error_chains() {
    let error = RemoteErr::from("text");
    assert_eq!((error.error(), error.to_string()), ("text".to_string(), "text".to_string()));
    assert_eq!(RemoteErr::from("owned".to_string()), RemoteErr("owned".to_string()));
    let source = anyhow::anyhow!("boom");
    assert_remote_err_constructors(&source);

    assert_remote_err_is(&error, &source);

    assert_remote_err_found_in_chains(error, &source);
}

fn assert_handler_validity() {
    assert!(!HANDLER_INVALID.valid() && !HANDLER_LAST.valid() && HANDLER_LOCK_LOCK.valid() && HANDLER_RESTORE_CAPABILITY.valid());
    assert!(HANDLER_TEST.is_test_handler() && HANDLER_TEST2.is_test_handler() && !HANDLER_LOCK_LOCK.is_test_handler());
}

fn assert_handler_names() {
    assert_eq!(HANDLER_LOCK_LOCK.string(), "LockLock");
    assert_eq!(HandlerID(200).string(), "HandlerID(200)");
    assert_eq!(format!("{}", HANDLER_WALK_DIR), "WalkDir");
    let first = make_sub_handler_id(HANDLER_TEST, "drive1");
    assert_eq!(first, make_sub_handler_id(HANDLER_TEST, "drive1"));
    assert_ne!(first, make_sub_handler_id(HANDLER_TEST, "drive2"));
    assert_eq!(first.string().len(), 64);
    assert_eq!(SubHandlerID::default().0, [0u8; 32]);
    assert_eq!(format!("{}", OP_PING), "Ping");
}

#[test]
fn handler_ids_are_valid_between_invalid_and_last_and_print_their_names() {
    assert_handler_validity();
    assert_handler_names();
}

fn assert_registration_refusals(local: &Manager) {
    let stream: StreamHandlerFn = Arc::new(|_ctx: Ctx, _payload: Vec<u8>, _out: mpsc::Sender<Vec<u8>>| Box::pin(async { None }));
    let make = |subroute: &str| StreamHandler { handle: stream.clone(), subroute: subroute.to_string(), out_capacity: 1 };
    // registering the same stream id with a subroute twice
    local.register_streaming_handler(HANDLER_LOCK_LOCK, make("drive1")).unwrap();
    let error = local.register_streaming_handler(HANDLER_LOCK_LOCK, make("drive1")).unwrap_err();
    assert_eq!(error.to_string(), MuxProtoError::HandlerAlreadyExists.to_string());
    local.register_streaming_handler(HANDLER_LOCK_LOCK, make("drive2")).unwrap();
    let single = local.register_single_handler(HANDLER_LOCK_R_LOCK, Arc::new(|payload: Vec<u8>| (Some(payload), None)), &["drive1"]);
    single.unwrap();
    let again = local.register_single_handler(HANDLER_LOCK_R_LOCK, Arc::new(|payload: Vec<u8>| (Some(payload), None)), &["drive1"]);
    assert!(again.unwrap_err().to_string().contains("subroute:drive1"));
    assert_eq!(local.register_streaming_handler(HANDLER_INVALID, make("")).unwrap_err().to_string(), MuxProtoError::UnknownHandler.to_string());
}

fn assert_local_registry(local: &Manager) {
    assert!(local.connection("http://nobody:1").is_none());
    assert_eq!(local.targets().len(), 1);
    let stats = local.conn_stats();
    assert_eq!(stats.connected, 1);
}

// The error text of new_manager for options changed by `tweak` (None when the manager is created).
fn manager_error_with(tweak: &dyn Fn(&mut ManagerOptions)) -> Option<String> {
    let hosts = vec!["http://a:1".to_string(), "http://b:1".to_string()];
    let mut options = ManagerOptions {
        dialer: Some(connect_ws(None, Arc::new(dummy_new_token), None)),
        local: hosts[0].clone(),
        hosts: hosts.clone(),
        auth_fn: Some(Arc::new(dummy_new_token)),
        auth_token: Some(Arc::new(dummy_token_validate)),
        block_connect: Some(tokio::sync::watch::channel(false).1),
        route_path: ROUTE_PATH.to_string(),
        ..Default::default()
    };
    tweak(&mut options);
    new_manager(Ctx::background(), options).err().map(|error| error.to_string())
}

fn assert_manager_option_errors() {
    assert_eq!(manager_error_with(&|_| {}), None);
    assert_eq!(manager_error_with(&|options| options.auth_token = None).unwrap(), "grid: AuthToken not set");
    assert_eq!(manager_error_with(&|options| options.dialer = None).unwrap(), "grid: Dialer not set");
    assert_eq!(manager_error_with(&|options| options.auth_fn = None).unwrap(), "grid: AuthFn not set");
    assert_eq!(manager_error_with(&|options| options.hosts.push("http://a:1".to_string())).unwrap(), "grid: local host found multiple times");
    assert!(manager_error_with(&|options| options.local = "http://elsewhere:1".to_string()).unwrap().contains("not found in cluster setup"));
}

// a manager that is its own only host has nobody to talk to
fn assert_lone_manager_has_no_targets() {
    let alone = ManagerOptions {
        dialer: Some(connect_ws(None, Arc::new(dummy_new_token), None)),
        local: "http://a:1".to_string(),
        hosts: vec!["http://a:1".to_string()],
        auth_fn: Some(Arc::new(dummy_new_token)),
        auth_token: Some(Arc::new(dummy_token_validate)),
        ..Default::default()
    };
    assert!(new_manager(Ctx::background(), alone).unwrap().targets().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn registration_and_construction_refuse_what_cannot_work() {
    let (grid, local, _remote, _connection) = two_nodes().await;
    assert_registration_refusals(&local);
    assert_local_registry(&local);
    assert_manager_option_errors();
    assert_lone_manager_has_no_targets();
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[should_panic(expected = "CONN ping interval too low")]
async fn the_ping_interval_of_a_connection_cannot_be_set_below_one_second() {
    let grid = setup_test_grid(2).await.unwrap();
    let connection = grid.managers[0].connection(&grid.hosts[1]).unwrap();
    connection.debug_msg(DEBUG_SET_CONN_PING_DURATION, &[DebugArg::Duration(Duration::from_millis(10))]);
}
