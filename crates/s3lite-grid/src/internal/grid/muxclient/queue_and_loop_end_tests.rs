//! The ends of a mux client that were only reached when the scheduler happened to run a task: the message a full out
//! queue keeps waiting, the checksum a frame carries, and the two ways the loop of a stream gives up. Every test drives
//! the real function with a double of the channel and asserts what the requester or the writer sees.
use super::*;
use crate::internal::grid::connection::{err_disconnected, Connection};
use crate::internal::grid::msg::{FLAG_CR_CXXH3, Message, OP_CONNECT_MUX, OP_DISCONNECT_SERVER_MUX, OP_REQUEST};
use crate::internal::grid::*;
use crate::prelude::Error;
use crate::transport_tests::support::server_side;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::sync::mpsc;

// How many messages the out queue holds: Connection::out_queue_len is private to the connection module.
fn queued_messages(connection: &Connection) -> usize {
    connection.out_queue_tx.max_capacity() - connection.out_queue_tx.capacity()
}

#[tokio::test]
async fn a_message_that_finds_the_out_queue_full_is_queued_when_a_place_comes_free() {
    let (manager, connection) = server_side();
    let capacity = connection.out_queue_tx.max_capacity();
    for _ in 0..capacity {
        connection.out_queue_tx.try_send(Vec::new()).unwrap();
    }
    assert_eq!(queued_messages(&connection), capacity, "the queue holds everything and has no place left");
    // the surplus cannot be queued: send_sync hands it to a task that waits for a place
    connection.send_sync(&Ctx::background(), vec![0xc1]);
    assert_eq!(queued_messages(&connection), capacity, "the surplus is not in the queue while it is full");
    // one message leaves for the writer: the waiting message takes its place
    let leaving = connection.out_queue_rx.lock().await.recv().await.expect("a queued message");
    assert!(leaving.is_empty(), "the writer takes the oldest message");
    let handed_over = tokio::time::timeout(Duration::from_secs(10), async {
        let mut queue = connection.out_queue_rx.lock().await;
        while let Some(message) = queue.recv().await {
            if message == vec![0xc1u8] {
                return true;
            }
        }
        false
    })
    .await;
    assert!(matches!(handed_over, Ok(true)), "the message that waited for room reached the writer");
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test(start_paused = true)]
async fn a_message_that_waits_for_room_is_dropped_when_the_caller_goes_away() {
    let (manager, connection) = server_side();
    let capacity = connection.out_queue_tx.max_capacity();
    for _ in 0..capacity {
        connection.out_queue_tx.try_send(Vec::new()).unwrap();
    }
    let ctx = Ctx::background().child();
    connection.send_sync(&ctx, vec![0xc1]);
    ctx.cancel();
    // while the queue is still full the end of the caller is the only thing the waiting task can react to
    tokio::task::yield_now().await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    // a place comes free only afterwards: the message of the ended caller is already gone
    connection.out_queue_rx.lock().await.recv().await.expect("a queued message");
    assert_eq!(queued_messages(&connection), capacity - 1, "the surplus never entered the queue");
    let mut left = 0usize;
    {
        let mut queue = connection.out_queue_rx.lock().await;
        while queue.try_recv().is_ok() {
            left += 1;
        }
    }
    assert_eq!(left, capacity - 1, "the queue holds only the messages that fitted at once");
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test]
async fn a_message_sent_on_an_ended_context_queues_nothing() {
    let (manager, connection) = server_side();
    let ctx = Ctx::background().child();
    ctx.cancel();
    connection.send_sync(&ctx, vec![1, 2, 3]);
    assert!(connection.out_queue_rx.lock().await.try_recv().is_err(), "an ended caller queues nothing at all");
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test]
async fn a_roundtrip_that_got_no_answer_at_all_is_a_disconnection() {
    let (manager, connection) = server_side();
    let client = connection.new_mux_client(Ctx::background()).unwrap();
    // the channel of the responses ended without ever carrying one
    assert_eq!(client.single_result(None).unwrap_err().to_string(), err_disconnected().to_string());
    // a response without a payload is an empty answer, and the error of the server wins over its payload
    assert_eq!(client.single_result(Some(Response { msg: None, err: None })).unwrap(), Vec::<u8>::new());
    let failure = client.single_result(Some(Response { msg: Some(vec![7u8]), err: Some(Error::msg("the server said no")) })).unwrap_err();
    assert_eq!(failure.to_string(), "the server said no");
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test]
async fn a_connection_that_checksums_appends_the_hash_of_the_frame() {
    let (manager, connection) = server_side();
    let mut client = new_mux_client(Ctx::background(), 7, connection.clone());
    Arc::get_mut(&mut client).expect("this mux client has one owner alone").base_flags = FLAG_CR_CXXH3;
    let (tx, _rx) = mpsc::channel::<Response>(1);
    let request = Message { op: OP_REQUEST, handler: HANDLER_TEST, payload: Some(b"body".to_vec()), ..Default::default() };
    client.register_and_send(ChanTx::new(tx), request).unwrap();
    let framed = connection.out_queue_rx.lock().await.recv().await.expect("the request of the client");
    let (frame, hash) = framed.split_at(framed.len() - 4);
    let given = u32::from_le_bytes(hash.try_into().unwrap());
    assert_eq!(given, xxhash_rust::xxh3::xxh3_64(frame) as u32, "the frame ends with the hash of everything before it");
    let mut back = Message::default();
    back.parse(&framed).expect("a peer reads the frame and its hash");
    assert_eq!((back.op, back.mux_id, back.payload.as_deref()), (OP_REQUEST, client.mux_id.load(Ordering::SeqCst), Some(&b"body"[..])));
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test]
async fn a_client_that_is_closed_answers_no_second_error_and_sends_no_second_disconnect() {
    let (manager, connection) = server_side();
    let client = connection.new_mux_client(Ctx::background()).unwrap();
    let (tx, mut rx) = mpsc::channel::<Response>(1);
    let handler = ChanTx::new(tx);
    client.add_error_non_blocking_close(&handler, Error::msg("the first failure"));
    assert!(client.is_closed(), "the client closed itself and told the server");
    let told = connection.out_queue_rx.lock().await.recv().await.expect("the disconnect of the server mux");
    let mut message = Message::default();
    message.parse(&told).unwrap();
    assert_eq!((message.op, message.mux_id), (OP_DISCONNECT_SERVER_MUX, client.mux_id.load(Ordering::SeqCst)));
    let first = client.resp_err.lock().as_ref().map(|failure| failure.to_string());
    // the second error finds the client closed: nothing is kept, nothing is queued, nothing is delivered
    client.add_error_non_blocking_close(&handler, Error::msg("the second failure"));
    assert_eq!(client.resp_err.lock().as_ref().map(|failure| failure.to_string()), first, "the first failure stays the reason of the stream");
    assert!(connection.out_queue_rx.lock().await.try_recv().is_err(), "the server is not told twice");
    let delivered = rx.recv().await.expect("what the requester was told");
    assert_eq!(delivered.err.unwrap().to_string(), "the first failure");
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test(start_paused = true)]
async fn a_stream_that_gets_no_pong_to_its_ping_ends_as_disconnected() {
    let (manager, connection) = server_side();
    connection.conn_mu.lock().client_ping_interval = Duration::from_millis(10);
    let client = connection.new_mux_client(Ctx::background()).unwrap();
    let (tx, mut rx) = mpsc::channel::<Response>(1);
    let handler = ChanTx::new(tx);
    let (_server_tx, mut server_rx) = mpsc::channel::<Response>(1); // the server answers nothing at all
    let loop_task = tokio::spawn({
        let (client, handler) = (client.clone(), handler.clone());
        async move { client.handle_one_way_stream_loop(&handler, &mut server_rx).await }
    });
    tokio::task::yield_now().await; // the loop waits in its select and has taken its first pong
    client.last_pong.store(unix_nano_now() - Duration::from_secs(10).as_nanos() as i64, Ordering::SeqCst);
    loop_task.await.unwrap();
    assert!(client.is_closed(), "the client gave up on the server that stopped answering its pings");
    let delivered = rx.recv().await.expect("the reason of the end");
    assert_eq!(delivered.err.unwrap().to_string(), err_disconnected().to_string());
    assert_eq!(client.resp_err.lock().as_ref().map(|failure| failure.to_string()), Some(err_disconnected().to_string()));
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test(start_paused = true)]
async fn a_requester_that_stops_reading_while_the_server_goes_silent_ends_the_stream() {
    let (manager, connection) = server_side();
    connection.conn_mu.lock().client_ping_interval = Duration::from_millis(10);
    let client = connection.new_mux_client(Ctx::background()).unwrap();
    let (tx, mut rx) = mpsc::channel::<Response>(1);
    tx.try_send(Response { msg: Some(vec![9u8]), err: None }).expect("the requester reads nothing");
    let handler = ChanTx::new(tx);
    let (server_tx, mut server_rx) = mpsc::channel::<Response>(1);
    server_tx.try_send(Response { msg: Some(vec![1u8]), err: None }).expect("one response of the server");
    let loop_task = tokio::spawn({
        let (client, handler) = (client.clone(), handler.clone());
        async move { client.handle_one_way_stream_loop(&handler, &mut server_rx).await }
    });
    tokio::task::yield_now().await; // the loop is handing the response over and pings while it waits for room
    client.last_pong.store(unix_nano_now() - Duration::from_secs(10).as_nanos() as i64, Ordering::SeqCst);
    loop_task.await.unwrap();
    assert!(client.is_closed(), "the stream ended while the response could not be handed over");
    // the response the requester had not read stays its own, and the reason of the end follows it
    assert_eq!(rx.recv().await.expect("the response left in the channel").msg, Some(vec![9u8]));
    let delivered = rx.recv().await.expect("the reason of the end");
    assert_eq!(delivered.err.unwrap().to_string(), err_disconnected().to_string());
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test]
async fn the_loop_of_a_stream_deletes_its_mux_when_the_caller_ends_it() {
    let (manager, connection) = server_side();
    connection.update_state(STATE_CONNECTED);
    let client = connection.new_mux_client(Ctx::background()).unwrap();
    let mux_id = client.mux_id.load(Ordering::SeqCst);
    let mut stream = client.request_stream(HANDLER_TEST, b"go", 4).await.unwrap();
    assert!(connection.outgoing.load(&mux_id).is_some(), "the mux of the stream is registered on the connection");
    // the caller ends the mux: the responses of the server stop coming and the loop of the stream finishes
    client.close();
    stream.results(|_bytes| Ok(())).await.expect("a stream the caller ends well has no error");
    assert!(connection.outgoing.load(&mux_id).is_none(), "the loop of the stream deleted its mux when it ended");
    let mut queue = connection.out_queue_rx.lock().await;
    let mut opened = Message::default();
    opened.parse(&queue.recv().await.expect("the message that opened the stream")).unwrap();
    assert_eq!((opened.op, opened.mux_id, opened.handler), (OP_CONNECT_MUX, mux_id, HANDLER_TEST));
    let mut told = Message::default();
    told.parse(&queue.recv().await.expect("the disconnect of the server mux")).unwrap();
    assert_eq!((told.op, told.mux_id), (OP_DISCONNECT_SERVER_MUX, mux_id));
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

// The deadline of a stream ends its context by the clock alone: `Ctx::err` sees the instant as soon as it has passed, before the
// timer task of the context got to cancel the token. This test keeps its current-thread runtime busy, so that task cannot run: the
// loop finds the end of the responses and a context that has ended by its deadline, whatever order the scheduler would give them.
#[tokio::test]
async fn a_stream_whose_responses_end_after_its_deadline_passed_ends_with_the_deadline() {
    let (manager, connection) = server_side();
    let client = new_mux_client(Ctx::background().with_timeout(Duration::from_millis(50)), 7, connection.clone());
    let (tx, mut rx) = mpsc::channel::<Response>(1);
    let handler = ChanTx::new(tx);
    let (server_tx, mut server_rx) = mpsc::channel::<Response>(1);
    drop(server_tx); // the responses of the server ended
    std::thread::sleep(Duration::from_millis(120)); // the deadline passes while nothing else can run
    client.handle_one_way_stream_loop(&handler, &mut server_rx).await;
    assert!(client.is_closed(), "the client closed itself when its stream ended");
    let delivered = rx.recv().await.expect("the reason of the end");
    assert_eq!(delivered.err.unwrap().to_string(), "context deadline exceeded");
    assert_eq!(client.resp_err.lock().as_ref().map(|failure| failure.to_string()), Some("context deadline exceeded".to_string()));
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}
