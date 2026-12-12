//! A stream whose consumer is behind has no room for one more response. What arrives then cannot be queued, and the stream
//! must not end like one the server finished.
use super::{ChanTx, MuxClient, Response};
use crate::internal::grid::connection::Connection;
use crate::internal::grid::handlers::RemoteErr;
use crate::internal::grid::msg::{Message, PongMsg, OP_REQUEST};
use crate::internal::grid::stream::Stream;
use crate::internal::grid::{Manager, HANDLER_TEST};
use crate::transport_tests::support::server_side;
use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tokio::sync::mpsc;

/// A stream of which nothing is read, after as many responses as it has room for.
async fn full_stream() -> (Arc<Manager>, Arc<Connection>, Arc<MuxClient>, Stream) {
    let (manager, connection) = server_side();
    let client = connection.new_mux_client(Ctx::background()).unwrap();
    let stream = client.request_stream(HANDLER_TEST, b"go", 1).await.unwrap();
    let first = client.recv_seq.load(Ordering::SeqCst);
    // one for the consumer, one in the hands of the stream's loop, one that waits behind it
    for seq in first..first + 3 {
        client.response(seq, Response { msg: Some(vec![1]), err: None });
        tokio::task::yield_now().await;
    }
    (manager, connection, client, stream)
}

async fn failure_of(mut stream: Stream) -> String {
    let mut seen = 0;
    let result = stream.results(|_| { seen += 1; Ok(()) }).await;
    let error = result.expect_err("a stream that was cut short does not end as success");
    assert_eq!(seen, 3, "what had been queued is delivered before the reason");
    error.to_string()
}

#[tokio::test]
async fn a_disconnect_of_the_server_that_finds_no_room_ends_the_stream_with_its_error() {
    let (_manager, _connection, client, stream) = full_stream().await;
    client.error(RemoteErr("the server gave up".to_string()));
    assert_eq!(failure_of(stream).await, "the server gave up");
}

#[tokio::test]
async fn a_failed_pong_that_finds_no_room_ends_the_stream_with_an_error() {
    let (_manager, _connection, client, stream) = full_stream().await;
    client.pong(PongMsg { not_found: true, ..Default::default() });
    assert_eq!(failure_of(stream).await, "remote terminated call");
}

#[tokio::test]
async fn a_response_that_finds_no_room_ends_the_stream_with_an_error() {
    let (_manager, _connection, client, stream) = full_stream().await;
    client.response(client.recv_seq.load(Ordering::SeqCst), Response { msg: Some(vec![2]), err: None });
    assert_eq!(failure_of(stream).await, "INTERNAL ERROR: Response was blocked");
}

// A single call has its answer once one response is queued: what comes after it takes nothing from the caller.
#[tokio::test]
async fn a_second_answer_to_a_single_call_leaves_the_first_one_alone() {
    let (_manager, connection) = server_side();
    let client = connection.new_mux_client(Ctx::background()).unwrap();
    client.single_resp.store(true, Ordering::SeqCst);
    let (tx, mut rx) = mpsc::channel::<Response>(1);
    let request = Message { op: OP_REQUEST, handler: HANDLER_TEST, ..Default::default() };
    client.register_and_send(ChanTx::new(tx), request).unwrap();
    let seq = client.recv_seq.load(Ordering::SeqCst);
    client.response(seq, Response { msg: Some(vec![1]), err: None });
    client.response(seq + 1, Response { msg: Some(vec![2]), err: None });
    assert!(client.is_closed());
    assert!(!client.ctx.is_cancelled(), "the call is not turned into a failure");
    assert_eq!(rx.recv().await.expect("the answer").msg, Some(vec![1]));
}

// The connection goes before the consumer has read what was queued: the reason is still the response that was lost.
#[tokio::test]
async fn a_lost_response_is_reported_when_the_connection_goes_too() {
    let (_manager, connection, client, mut stream) = full_stream().await;
    client.error(RemoteErr("the server gave up".to_string()));
    connection.disconnected();
    let error = stream.results(|_| Ok(())).await.expect_err("a stream that was cut short does not end as success");
    assert!(["the server gave up", "remote disconnected"].contains(&error.to_string().as_str()), "{error}");
}
