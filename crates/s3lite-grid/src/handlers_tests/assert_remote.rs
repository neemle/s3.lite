use crate::internal::grid::*;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use crate::handlers_tests::text::Text;
use crate::handlers_tests::unwritable::Unwritable;
use crate::handlers_tests::subroute_assert::{assert_stream_callback_and_handler_failures, assert_stream_results_async, assert_stream_results_in_order, named_rounds_server, two_nodes};
use crate::handlers_tests::rounds_serve::RoundsServe;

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

pub(super) fn assert_registration_refusals(local: &Manager) {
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

pub(super) fn assert_local_registry(local: &Manager) {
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

pub(super) fn assert_manager_option_errors() {
    assert_eq!(manager_error_with(&|_| {}), None);
    assert_eq!(manager_error_with(&|options| options.auth_token = None).unwrap(), "grid: AuthToken not set");
    assert_eq!(manager_error_with(&|options| options.dialer = None).unwrap(), "grid: Dialer not set");
    assert_eq!(manager_error_with(&|options| options.auth_fn = None).unwrap(), "grid: AuthFn not set");
    assert_eq!(manager_error_with(&|options| options.hosts.push("http://a:1".to_string())).unwrap(), "grid: local host found multiple times");
    assert!(manager_error_with(&|options| options.local = "http://elsewhere:1".to_string()).unwrap().contains("not found in cluster setup"));
}

// a manager that is its own only host has nobody to talk to
pub(super) fn assert_lone_manager_has_no_targets() {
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
