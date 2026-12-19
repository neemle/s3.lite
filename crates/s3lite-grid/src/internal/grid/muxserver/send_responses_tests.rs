//! The response sender of a stream's mux server ends when the mux is cancelled, whichever of its two waits the
//! cancellation finds it in. Each test lets the sender reach one wait and only then cancels, so only one arm of
//! the wait is ready and the pick of `select!` (random among ready arms) never decides which line a test covers. A last test
//! keeps its runtime until the detached removal of a disconnected mux ran.
use super::closed_mux_tests::mux_with;
use crate::internal::grid::DEBUG_SHUTDOWN;
use crate::transport_tests::support::server_side;
use parking_lot::Mutex as PMutex;
use std::sync::Arc;
use tokio::sync::mpsc;

/// Lets the spawned sender run until it waits for something that only the test can provide.
async fn settle() {
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn a_sender_that_waits_for_a_payload_ends_when_the_mux_is_cancelled() {
    let (manager, connection) = server_side();
    let server = Arc::new(mux_with(connection, None));
    let (payloads, to_send) = mpsc::channel::<Vec<u8>>(1);
    let (_release, out_block) = mpsc::channel::<()>(1);
    let sender = tokio::spawn({
        let server = server.clone();
        async move { server.send_responses(to_send, Arc::new(PMutex::new(None)), out_block).await }
    });
    settle().await;
    assert!(!sender.is_finished(), "nothing was handed over and nothing was cancelled: the sender waits for a payload");

    server.cancel();

    sender.await.expect("the sender ended by itself");
    drop(payloads);
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test]
async fn a_sender_that_waits_to_be_released_ends_when_the_mux_is_cancelled() {
    let (manager, connection) = server_side();
    let server = Arc::new(mux_with(connection, None));
    let (payloads, to_send) = mpsc::channel::<Vec<u8>>(1);
    let (_release, out_block) = mpsc::channel::<()>(1);
    payloads.send(b"a response".to_vec()).await.expect("the sender holds the receiver");
    let sender = tokio::spawn({
        let server = server.clone();
        async move { server.send_responses(to_send, Arc::new(PMutex::new(None)), out_block).await }
    });
    settle().await;
    assert!(!sender.is_finished(), "the payload is taken, the client has not released the next message: the sender waits");

    server.cancel();

    sender.await.expect("the sender ended by itself");
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

/// The removal of a mux that disconnects runs detached. The test stays until the detached task ran, so the runtime of the test
/// does not end before the task is polled: a task that is dropped unpolled leaves its body uncovered.
#[tokio::test]
async fn a_mux_that_disconnects_has_itself_removed_by_a_detached_task() {
    let (manager, connection) = server_side();
    let server = mux_with(connection, None);

    server.disconnect("the test ends this mux");
    settle().await;

    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}
