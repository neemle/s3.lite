//! A real manager that dials a raw websocket server: what the client does with a server that refuses, lies, goes away
//! or answers out of order.
use anyhow::anyhow;
use crate::support::{FakeConnection, FakeServer, RawPeer, TIMEOUT, eventually, read_head, read_raw_frame, server_frame};
use s3lite_grid::internal::grid::{
    Connection, DEBUG_SET_CLIENT_PING_DURATION, DEBUG_SET_CONN_PING_DURATION, DEBUG_SHUTDOWN,
    DebugArg, ERR_DISCONNECTED, FLAG_EOF, FLAG_PAYLOAD_IS_ERR, Flags, Manager, Message,
    MuxConnectError, MuxProtoError, OP_ACK_MUX, OP_CONNECT_MUX, OP_CONNECT_RESPONSE,
    OP_DISCONNECT_CLIENT_MUX, OP_DISCONNECT_SERVER_MUX, OP_MUX_CONNECT_ERROR, OP_MUX_SERVER_MSG,
    OP_PING, OP_PONG, OP_REQUEST, OP_RESPONSE, OP_UNBLOCK_SRV_MUX, PingMsg, PongMsg, Receiver,
    STATE_CONNECTED, Sender, Stream,
};
use s3lite_grid::internal::grid::handlers::{
    HANDLER_TEST, RemoteErr, Requester, RoundTripper, StreamHandler, StreamHandlerFn, Streamer,
    is_remote_err,
};
use super::support::{connection, manager, stream};
use base64::Engine as _;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;

async fn connected(server: &FakeServer, manager: &Arc<Manager>) -> (Arc<Connection>, FakeConnection) {
    let fake = server.accept_connected().await;
    let connection = manager.connection(&server.host).unwrap();
    tokio::time::timeout(TIMEOUT, connection.wait_for_connect(Ctx::background())).await.expect("connected within 5s").unwrap();
    (connection, fake)
}

fn register_stream(manager: &Manager) {
    let handle: StreamHandlerFn = Arc::new(|_ctx: Ctx, _payload: Vec<u8>, _out: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> { Box::pin(async { None }) });
    manager.register_streaming_handler(HANDLER_TEST, StreamHandler { handle, subroute: String::new(), out_capacity: 2 }).unwrap();
}

fn answer(request: &Message, payload: &[u8]) -> Message {
    Message { op: OP_RESPONSE, mux_id: request.mux_id, seq: 0, flags: FLAG_EOF, payload: Some(payload.to_vec()), ..Default::default() }
}

// Sends a request in a task and returns what the fake server sees of it.
async fn call(connection: &Arc<Connection>, fake: &mut FakeConnection, payload: &'static [u8]) -> (tokio::task::JoinHandle<anyhow::Result<Vec<u8>>>, Message) {
    let connection = connection.clone();
    let task = tokio::spawn(async move { connection.request(Ctx::background().with_timeout(Duration::from_secs(4)), HANDLER_TEST, payload).await });
    let request = fake.next(|message| message.op == OP_REQUEST).await;
    (task, request)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_that_refuses_or_lies_is_dialled_again_until_it_accepts() {
    let server = FakeServer::start().await;
    let manager = server.manager_dialing(|_| {});

    let mut first = server.accept().await;
    first.read_connect().await;
    assert_eq!(first.request.host, manager.connection(&server.host).unwrap().local);
    first.answer_connect(false, "go away").await;

    // the wrong operation
    let mut second = server.accept().await;
    second.read_connect().await;
    second.send(Message { op: OP_PING, ..Default::default() }).await;

    // an answer that is no message
    let mut third = server.accept().await;
    third.read_connect().await;
    third.send_bytes(vec![0xc1, 0xc1]).await;

    // an answer that is a message with a payload that is no connect response
    let mut fourth = server.accept().await;
    fourth.read_connect().await;
    fourth.send(Message { op: OP_CONNECT_RESPONSE, payload: Some(vec![0xc1]), ..Default::default() }).await;

    let (connection, _fake) = connected(&server, &manager).await;
    assert_eq!(connection.state(), STATE_CONNECTED);
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_that_is_not_a_websocket_server_is_dialled_again() {
    let server = FakeServer::start().await;
    let manager = server.manager_dialing(|_| {});

    // a refusal of the upgrade
    let (mut stream, _) = server.listener.accept().await.unwrap();
    read_head(&mut stream).await;
    stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n").await.unwrap();
    drop(stream);

    // a close right after the upgrade
    let accepted = server.accept().await;
    drop(accepted);

    // a text frame as the answer to the connect message
    let mut text = server.accept().await;
    text.read_connect().await;
    text.send_raw(&server_frame(0x81, b"hello")).await;

    // a close frame as the answer
    let mut close = server.accept().await;
    close.read_connect().await;
    close.send_raw(&server_frame(0x88, &[])).await;

    // a ping before the answer is answered by the client
    let mut pinging = server.accept().await;
    pinging.read_connect().await;
    pinging.send_raw(&server_frame(0x89, b"hello?")).await;
    let (first, payload) = read_raw_frame(&mut pinging.stream).await;
    assert_eq!(first, 0x8a);
    assert_eq!(payload.len(), 6);
    pinging.answer_connect(true, "").await;
    let connection = manager.connection(&server.host).unwrap();
    tokio::time::timeout(TIMEOUT, connection.wait_for_connect(Ctx::background())).await.expect("connected").unwrap();
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

// the plain answer
async fn assert_plain_answer(connection: &Arc<Connection>, fake: &mut FakeConnection) {
    let (task, request) = call(connection, fake, b"one").await;
    assert_eq!(request.payload.as_deref(), Some(&b"one"[..]));
    fake.send(answer(&request, b"1")).await;
    assert_eq!(task.await.unwrap().unwrap(), b"1");
}

// the answer is an error of the remote handler
async fn assert_remote_error_answer(connection: &Arc<Connection>, fake: &mut FakeConnection) {
    let (task, request) = call(connection, fake, b"two").await;
    fake.send(Message { flags: FLAG_EOF | FLAG_PAYLOAD_IS_ERR, ..answer(&request, b"handler failed") }).await;
    let error = task.await.unwrap().unwrap_err();
    assert_eq!(is_remote_err(&error), Some(RemoteErr("handler failed".to_string())));
}

// an answer with the wrong sequence number
async fn assert_wrong_sequence_answer(connection: &Arc<Connection>, fake: &mut FakeConnection) {
    let (task, request) = call(connection, fake, b"three").await;
    fake.send(Message { seq: 5, ..answer(&request, b"x") }).await;
    assert_eq!(task.await.unwrap().unwrap_err().to_string(), MuxProtoError::IncorrectSequence.to_string());
}

async fn assert_answer_kinds(connection: &Arc<Connection>, fake: &mut FakeConnection) {
    assert_plain_answer(connection, fake).await;
    assert_remote_error_answer(connection, fake).await;
    assert_wrong_sequence_answer(connection, fake).await;
}

// the server rejects the mux
async fn assert_mux_connect_error_answer(connection: &Arc<Connection>, fake: &mut FakeConnection) {
    let (task, request) = call(connection, fake, b"four").await;
    let refusal = MuxConnectError { error: "no such handler".to_string() }.marshal_msg(Vec::new()).unwrap();
    fake.send(Message { op: OP_MUX_CONNECT_ERROR, mux_id: request.mux_id, payload: Some(refusal), ..Default::default() }).await;
    assert_eq!(task.await.unwrap().unwrap_err().to_string(), "no such handler");
}

// the server disconnects the mux with a reason
async fn assert_disconnect_with_reason(connection: &Arc<Connection>, fake: &mut FakeConnection) {
    let (task, request) = call(connection, fake, b"five").await;
    fake.send(Message { op: OP_DISCONNECT_CLIENT_MUX, mux_id: request.mux_id, flags: FLAG_PAYLOAD_IS_ERR, payload: Some(b"shutting down".to_vec()), ..Default::default() }).await;
    assert_eq!(task.await.unwrap().unwrap_err().to_string(), "shutting down");
}

// the server disconnects the mux without a reason
async fn assert_disconnect_without_reason(connection: &Arc<Connection>, fake: &mut FakeConnection) {
    let (task, request) = call(connection, fake, b"six").await;
    fake.send(Message { op: OP_DISCONNECT_CLIENT_MUX, mux_id: request.mux_id, ..Default::default() }).await;
    assert_eq!(task.await.unwrap().unwrap_err().to_string(), ERR_DISCONNECTED.to_string());
}

async fn assert_mux_refusals(connection: &Arc<Connection>, fake: &mut FakeConnection) {
    assert_mux_connect_error_answer(connection, fake).await;
    assert_disconnect_with_reason(connection, fake).await;
    assert_disconnect_without_reason(connection, fake).await;
}

// two answers in one merged message
async fn assert_merged_answers(connection: &Arc<Connection>, fake: &mut FakeConnection) {
    let (first_task, first) = call(connection, fake, b"seven").await;
    let (second_task, second) = call(connection, fake, b"eight").await;
    fake.send_bytes(RawPeer::merged(&[answer(&first, b"7"), answer(&second, b"8")])).await;
    assert_eq!((first_task.await.unwrap().unwrap(), second_task.await.unwrap().unwrap()), (b"7".to_vec(), b"8".to_vec()));
}

// one answer in three fragments with a ping in between
async fn assert_fragmented_answer(connection: &Arc<Connection>, fake: &mut FakeConnection) {
    let (task, request) = call(connection, fake, b"nine").await;
    let wire = answer(&request, b"nine fragments").marshal_msg(Vec::new()).unwrap();
    let (test_first, rest) = wire.split_at(4);
    let (test_second, value) = rest.split_at(7);
    fake.send_raw(&server_frame(0x02, test_first)).await;
    fake.send_raw(&server_frame(0x09, b"p")).await;
    fake.send_raw(&server_frame(0x00, test_second)).await;
    fake.send_raw(&server_frame(0x80, value)).await;
    assert_eq!(task.await.unwrap().unwrap(), b"nine fragments");
}

async fn assert_merged_and_fragmented_answers(connection: &Arc<Connection>, fake: &mut FakeConnection) {
    assert_merged_answers(connection, fake).await;
    assert_fragmented_answer(connection, fake).await;
}

// a request nobody answers ends with its deadline, and the answer that comes too late is dropped
async fn assert_late_answer_is_dropped(connection: &Arc<Connection>, fake: &mut FakeConnection) {
    let started = tokio::time::Instant::now();
    let error = connection.request(Ctx::background().with_timeout(Duration::from_millis(300)), HANDLER_TEST, b"late").await.unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(3), "{error}");
    let late = fake.next(|message| message.op == OP_REQUEST && message.payload.as_deref() == Some(&b"late"[..])).await;
    fake.send(answer(&late, b"too late")).await;
}

// the connection goes on after the late answer
async fn assert_connection_goes_on_after_late_answer(connection: &Arc<Connection>, fake: &mut FakeConnection) {
    let (task, request) = call(connection, fake, b"ten").await;
    fake.send(answer(&request, b"10")).await;
    assert_eq!(task.await.unwrap().unwrap(), b"10");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn answers_arrive_as_errors_out_of_order_merged_or_in_fragments() {
    let server = FakeServer::start().await;
    let manager = server.manager_dialing(|_| {});
    let (connection, mut fake) = connected(&server, &manager).await;
    assert_answer_kinds(&connection, &mut fake).await;
    assert_mux_refusals(&connection, &mut fake).await;
    assert_merged_and_fragmented_answers(&connection, &mut fake).await;
    assert_late_answer_is_dropped(&connection, &mut fake).await;
    assert_connection_goes_on_after_late_answer(&connection, &mut fake).await;
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_that_goes_away_fails_the_open_calls_and_is_dialled_again() {
    let server = FakeServer::start().await;
    let manager = server.manager_dialing(|_| {});
    let (connection, mut fake) = connected(&server, &manager).await;
    let (task, _request) = call(&connection, &mut fake, b"lost").await;
    drop(fake);
    let error = task.await.unwrap().unwrap_err();
    assert_eq!(error.to_string(), ERR_DISCONNECTED.to_string());
    eventually("the connection notices", || connection.state() != STATE_CONNECTED).await;

    let (connection, mut fake) = connected(&server, &manager).await;
    let (task, request) = call(&connection, &mut fake, b"again").await;
    fake.send(answer(&request, b"ok")).await;
    assert_eq!(task.await.unwrap().unwrap(), b"ok");
    assert!(connection.stats().reconnect_count >= 1);
    // a server that sends a close frame is gone as well
    fake.send_raw(&server_frame(0x88, &1001u16.to_be_bytes())).await;
    eventually("the close frame ends the connection", || connection.state() != STATE_CONNECTED).await;
    let (_connection, _fake) = connected(&server, &manager).await;
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

// Opens a stream and acknowledges it; returns the stream and the mux id the server sees.
async fn open_stream(connection: &Arc<Connection>, fake: &mut FakeConnection, ctx: Ctx) -> (Stream, u64) {
    let stream = connection.new_stream(ctx, HANDLER_TEST, b"go").await.unwrap();
    let opened = fake.next(|message| message.op == OP_CONNECT_MUX).await;
    assert_eq!(opened.payload.as_deref(), Some(&b"go"[..]));
    assert!(opened.flags & FLAG_EOF != Flags(0));
    fake.send(Message { op: OP_ACK_MUX, mux_id: opened.mux_id, seq: 0, ..Default::default() }).await;
    (stream, opened.mux_id)
}

async fn streaming_pair() -> (Arc<Manager>, Arc<Connection>, FakeConnection) {
    let server = FakeServer::start().await;
    let manager = server.manager_dialing(|_| {});
    register_stream(&manager);
    let (connection, fake) = connected(&server, &manager).await;
    (manager, connection, fake)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stream_is_read_to_its_end_and_the_server_is_unblocked_for_what_was_taken() {
    let (manager, connection, mut fake) = streaming_pair().await;
    let (mut stream, id) = open_stream(&connection, &mut fake, Ctx::background()).await;
    fake.send(Message { op: OP_MUX_SERVER_MSG, mux_id: id, seq: 1, payload: Some(b"a".to_vec()), ..Default::default() }).await;
    let reader = tokio::spawn(async move {
        let mut got = vec![];
        stream.results(|bytes| { got.push(bytes); Ok(()) }).await.map(|_| got)
    });
    let unblock = fake.next(|message| message.op == OP_UNBLOCK_SRV_MUX && message.mux_id == id).await;
    assert_eq!(unblock.seq, 1);
    fake.send(Message { op: OP_MUX_SERVER_MSG, mux_id: id, seq: 2, payload: Some(b"b".to_vec()), ..Default::default() }).await;
    fake.send(Message { op: OP_MUX_SERVER_MSG, mux_id: id, seq: 3, flags: FLAG_EOF, ..Default::default() }).await;
    assert_eq!(reader.await.unwrap().unwrap(), vec![b"a".to_vec(), b"b".to_vec()]);
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_error_of_the_handler_ends_the_stream() {
    let (manager, connection, mut fake) = streaming_pair().await;
    let (mut stream, id) = open_stream(&connection, &mut fake, Ctx::background()).await;
    fake.send(Message { op: OP_MUX_SERVER_MSG, mux_id: id, seq: 1, flags: FLAG_EOF | FLAG_PAYLOAD_IS_ERR, payload: Some(b"handler failed".to_vec()), ..Default::default() }).await;
    let error = stream.results(|_| Ok(())).await.unwrap_err();
    assert_eq!(is_remote_err(&error), Some(RemoteErr("handler failed".to_string())));
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_response_or_an_acknowledgement_out_of_sequence_ends_the_stream() {
    let (manager, connection, mut fake) = streaming_pair().await;
    let (mut stream, id) = open_stream(&connection, &mut fake, Ctx::background()).await;
    fake.send(Message { op: OP_MUX_SERVER_MSG, mux_id: id, seq: 4, payload: Some(b"x".to_vec()), ..Default::default() }).await;
    let error = stream.results(|_| Ok(())).await.unwrap_err();
    assert_eq!(error.to_string(), MuxProtoError::IncorrectSequence.to_string());

    let mut stream = connection.new_stream(Ctx::background(), HANDLER_TEST, b"go").await.unwrap();
    let id = fake.next(|message| message.op == OP_CONNECT_MUX).await.mux_id;
    fake.send(Message { op: OP_ACK_MUX, mux_id: id, seq: 7, ..Default::default() }).await;
    let error = stream.results(|_| Ok(())).await.unwrap_err();
    assert_eq!(error.to_string(), MuxProtoError::IncorrectSequence.to_string());
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_caller_that_gives_up_or_fails_in_its_callback_tells_the_server() {
    let (manager, connection, mut fake) = streaming_pair().await;
    let ctx = Ctx::background().child();
    let (mut stream, id) = open_stream(&connection, &mut fake, ctx.clone()).await;
    ctx.cancel();
    let _ = stream.results(|_| Ok(())).await;
    fake.next(|message| message.op == OP_DISCONNECT_SERVER_MUX && message.mux_id == id).await;

    let (mut stream, id) = open_stream(&connection, &mut fake, Ctx::background()).await;
    fake.send(Message { op: OP_MUX_SERVER_MSG, mux_id: id, seq: 1, payload: Some(b"x".to_vec()), ..Default::default() }).await;
    let error = stream.results(|_| Err(anyhow::anyhow!("callback failed"))).await.unwrap_err();
    assert_eq!(error.to_string(), "callback failed");
    fake.next(|message| message.op == OP_DISCONNECT_SERVER_MUX && message.mux_id == id).await;
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

// Opens a stream whose mux is acknowledged and returns it with its mux id.
async fn open_idle_stream(connection: &Arc<Connection>, fake: &mut FakeConnection) -> (Stream, u64) {
    let stream = connection.new_stream(Ctx::background(), HANDLER_TEST, b"go").await.unwrap();
    let id = fake.next(|message| message.op == OP_CONNECT_MUX).await.mux_id;
    fake.send(Message { op: OP_ACK_MUX, mux_id: id, seq: 0, ..Default::default() }).await;
    (stream, id)
}

// the pongs report the mux unknown
async fn assert_pongs_report_the_mux_unknown(connection: &Arc<Connection>, fake: &mut FakeConnection) {
    let (mut stream, id) = open_idle_stream(connection, fake).await;
    let ping = fake.next(|message| message.op == OP_PING && message.mux_id == id).await;
    let pong = PongMsg { not_found: true, ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    fake.send(Message { op: OP_PONG, mux_id: id, seq: ping.seq, payload: Some(pong), ..Default::default() }).await;
    let error = stream.results(|_| Ok(())).await.unwrap_err();
    assert_eq!(error.to_string(), "remote terminated call");
}

// the pongs carry an error
async fn assert_pongs_carry_an_error(connection: &Arc<Connection>, fake: &mut FakeConnection) {
    let (mut stream, id) = open_idle_stream(connection, fake).await;
    fake.next(|message| message.op == OP_PING && message.mux_id == id).await;
    let pong = PongMsg { err: Some("mux is sick".to_string()), ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    fake.send(Message { op: OP_PONG, mux_id: id, payload: Some(pong), ..Default::default() }).await;
    let error = stream.results(|_| Ok(())).await.unwrap_err();
    assert!(error.to_string().contains("mux is sick"), "{error}");
}

// a good pong keeps it alive, silence does not
async fn assert_a_good_pong_keeps_the_stream_alive_until_silence(connection: &Arc<Connection>, fake: &mut FakeConnection) {
    let (mut stream, id) = open_idle_stream(connection, fake).await;
    fake.next(|message| message.op == OP_PING && message.mux_id == id).await;
    let pong = PongMsg::default().marshal_msg(Vec::new()).unwrap();
    fake.send(Message { op: OP_PONG, mux_id: id, payload: Some(pong), ..Default::default() }).await;
    let started = tokio::time::Instant::now();
    let error = stream.results(|_| Ok(())).await.unwrap_err();
    assert_eq!(error.to_string(), ERR_DISCONNECTED.to_string());
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_idle_stream_pings_and_ends_when_the_pongs_stop_or_report_a_failure() {
    let server = FakeServer::start().await;
    let manager = server.manager_dialing(|_| {});
    register_stream(&manager);
    let (connection, mut fake) = connected(&server, &manager).await;
    connection.debug_msg(DEBUG_SET_CLIENT_PING_DURATION, &[DebugArg::Duration(Duration::from_millis(100))]);
    assert_pongs_report_the_mux_unknown(&connection, &mut fake).await;
    assert_pongs_carry_an_error(&connection, &mut fake).await;
    assert_a_good_pong_keeps_the_stream_alive_until_silence(&connection, &mut fake).await;
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_connection_pings_the_server_and_a_server_that_stays_silent_is_dialled_again() {
    let server = FakeServer::start().await;
    let manager = server.manager_dialing(|_| {});
    let (connection, fake) = connected(&server, &manager).await;
    connection.debug_msg(DEBUG_SET_CONN_PING_DURATION, &[DebugArg::Duration(Duration::from_secs(1))]);
    // the interval of the running write loop is read at its start: a fresh connection picks it up
    drop(fake);
    eventually("disconnect", || connection.state() != STATE_CONNECTED).await;
    let (connection, mut fake) = connected(&server, &manager).await;
    let ping = fake.next(|message| message.op == OP_PING && message.mux_id == 0).await;
    let mut body = PingMsg::default();
    body.unmarshal_msg(ping.payload.as_deref().unwrap()).unwrap();
    let pong = PongMsg { time: body.time, ..Default::default() }.marshal_msg(Vec::new()).unwrap();
    fake.send(Message { op: OP_PONG, payload: Some(pong), ..Default::default() }).await;
    eventually("the ping time is recorded", || connection.stats().last_ping_ms >= 0.0 && connection.stats().last_pong_time > std::time::SystemTime::UNIX_EPOCH).await;
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_consumer_that_does_not_read_while_the_server_stays_silent_loses_the_stream_to_the_ping_check() {
    let (manager, connection, mut fake) = streaming_pair().await;
    connection.debug_msg(DEBUG_SET_CLIENT_PING_DURATION, &[DebugArg::Duration(Duration::from_millis(100))]);
    let (mut stream, id) = open_stream(&connection, &mut fake, Ctx::background()).await;
    for seq in 1..=3 {
        fake.send(Message { op: OP_MUX_SERVER_MSG, mux_id: id, seq, payload: Some(vec![seq as u8]), ..Default::default() }).await;
    }
    // nobody takes the responses and the server never answers the pings of the stream
    tokio::time::sleep(Duration::from_millis(700)).await;
    let mut got = vec![];
    // the stream is over, with the disconnect or with what had been taken before it: not all of it is delivered
    let _ = stream.results(|bytes| { got.push(bytes); Ok(()) }).await;
    assert!(!got.is_empty() && got.len() < 3, "{got:?}");
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_that_ignores_the_flow_control_loses_the_stream() {
    let (manager, connection, mut fake) = streaming_pair().await;
    let (mut stream, id) = open_stream(&connection, &mut fake, Ctx::background()).await;
    // the stream holds two responses; the server sends many more than it was allowed to
    for seq in 1..=8 {
        fake.send(Message { op: OP_MUX_SERVER_MSG, mux_id: id, seq, payload: Some(vec![seq as u8]), ..Default::default() }).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    let mut got = 0;
    let _ = stream.results(|_| { got += 1; Ok(()) }).await;
    assert!(got > 0 && got < 8, "{got}");
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}
