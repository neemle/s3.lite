use crate::support::*;
use s3lite_grid::internal::grid::*;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;
use crate::client_side::answer_assert::{connected, open_stream, register_stream, streaming_pair};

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
