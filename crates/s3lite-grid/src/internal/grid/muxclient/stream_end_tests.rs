//! How a client side stream ends or never starts to ping: a server that goes silent while the consumer is not reading, a stream
//! whose deadline is shorter than the ping interval, and a stream the caller ends with the EOF cause instead of an error.
//! The connection is the real one of a manager that is never dialled; the server's messages are fed to the mux client.
use super::*;
use crate::internal::grid::connection::err_disconnected;
use crate::internal::grid::*;
use crate::transport_tests::support::server_side;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::sync::mpsc;

#[tokio::test(start_paused = true)]
async fn a_server_that_goes_silent_while_the_consumer_is_not_reading_ends_the_stream_as_disconnected() {
    let (manager, connection) = server_side();
    connection.update_state(STATE_CONNECTED);
    connection.conn_mu.lock().client_ping_interval = Duration::from_secs(1);
    let client = connection.new_mux_client(Ctx::background()).unwrap();
    let mut stream = client.request_stream(HANDLER_TEST, b"go", 4).await.unwrap();
    tokio::task::yield_now().await; // the stream's loop starts (and takes the time of its first pong)
    // the server sends three messages; the consumer reads none, so the second one waits for room
    let first = client.recv_seq.load(Ordering::SeqCst);
    for seq in first..first + 3 {
        client.response(seq, Response { msg: Some(vec![seq as u8]), err: None });
    }
    tokio::task::yield_now().await;
    // and the server's pongs stop: the last sign of life is older than two intervals
    client.last_pong.store(unix_nano_now() - Duration::from_secs(10).as_nanos() as i64, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(client.is_closed(), "the client gave up on the silent server");
    // the consumer still gets what was delivered, then the reason
    let mut seen = vec![];
    let error = stream.results(|bytes| { seen.push(bytes); Ok(()) }).await.unwrap_err();
    assert_eq!(seen.len(), 1, "only the message that had room was delivered");
    assert_eq!(error.to_string(), err_disconnected().to_string());
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test]
async fn a_stream_with_a_deadline_shorter_than_the_ping_interval_is_not_pinged() {
    let (manager, connection) = server_side();
    connection.update_state(STATE_CONNECTED);
    let short = connection.new_mux_client(Ctx::background().with_timeout(Duration::from_millis(500))).unwrap();
    assert!(short.start_ping_timer().is_none(), "it ends before the first ping would be due");
    let long = connection.new_mux_client(Ctx::background().with_timeout(Duration::from_secs(600))).unwrap();
    assert!(long.start_ping_timer().is_some());
    let unbounded = connection.new_mux_client(Ctx::background()).unwrap();
    assert!(unbounded.start_ping_timer().is_some());
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test]
async fn a_stream_the_caller_ends_with_the_eof_cause_ends_quietly() {
    let (manager, connection) = server_side();
    connection.update_state(STATE_CONNECTED);
    let client = connection.new_mux_client(Ctx::background()).unwrap();
    let (tx, mut rx) = mpsc::channel::<Response>(1);
    let handler = ChanTx::new(tx);
    client.cancel_fn.cancel_with_cause(Some(StreamError::StreamEof.into()));
    client.on_stream_cancelled(&handler);
    assert!(!client.is_closed(), "the end of the stream is not a failure: the server is not told to drop the mux");
    assert!(rx.try_recv().is_err(), "and no error is delivered");
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test]
async fn a_consumer_that_ends_its_stream_with_the_eof_cause_still_gets_every_later_response() {
    let ctx = Ctx::background().child();
    let (tx, rx) = mpsc::channel::<Response>(4);
    let mut stream = Stream { responses: rx, mux_id: 1, ctx: ctx.clone() };
    let reader = tokio::spawn(async move {
        let mut seen = vec![];
        stream.results(|bytes| { seen.push(bytes); Ok(()) }).await.map(|_| seen)
    });
    // the reader waits for responses; the consumer ends the context with the EOF cause, then the server's last responses arrive
    tokio::task::yield_now().await;
    ctx.cancel_with_cause(Some(StreamError::StreamEof.into()));
    tokio::task::yield_now().await;
    for byte in [1u8, 2] {
        tx.send(Response { msg: Some(vec![byte]), err: None }).await.unwrap();
    }
    drop(tx);
    assert_eq!(reader.await.unwrap().unwrap(), vec![vec![1u8], vec![2u8]]);
}

#[tokio::test]
async fn a_client_that_was_closed_with_nothing_left_to_tell_says_nothing_when_its_stream_is_cancelled() {
    let (manager, connection) = server_side();
    let client = connection.new_mux_client(Ctx::background()).unwrap();
    let (tx, mut responses) = mpsc::channel(1);
    let handler = ChanTx::new(tx);
    client.close_locked(&mut client.resp_mu.lock());
    client.cancel_fn.cancel();

    client.on_stream_cancelled(&handler);

    assert!(responses.try_recv().is_err(), "no error is made up for a call that was closed in order");
    assert!(client.resp_err.lock().is_none());
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}
