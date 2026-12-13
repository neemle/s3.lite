//! The reconnect lock of a connection is held across awaits while a new incarnation of the remote is adopted: waiting for it
//! must not take a thread of the runtime, and an adoption that is dropped half way must leave it free.
use crate::transport_tests::support::server_side;
use futures::poll;

#[tokio::test]
async fn an_adoption_dropped_or_in_progress_never_blocks_the_next_one() {
    let (_manager, connection) = server_side();
    // a previous incarnation of the remote whose read and write loops have not ended yet
    *connection.remote_id.lock() = Some(uuid::Uuid::from_bytes([1u8; 16]));
    connection.handle_msg_wg.add_entry(1);

    let mut dropped = Box::pin(connection.adopt_remote([2u8; 16]));
    assert!(poll!(dropped.as_mut()).is_pending(), "the adoption waits for the previous loops");
    drop(dropped);
    assert!(connection.reconnect_mu.try_lock().is_ok(), "a dropped adoption releases the lock");

    let mut first = Box::pin(connection.adopt_remote([3u8; 16]));
    assert!(poll!(first.as_mut()).is_pending());
    let mut second = Box::pin(connection.adopt_remote([4u8; 16]));
    assert!(poll!(second.as_mut()).is_pending(), "the next adoption waits without blocking its thread");

    connection.handle_msg_wg.done();
    drop(first.await);
    drop(second.await);
    assert_eq!(*connection.remote_id.lock(), Some(uuid::Uuid::from_bytes([4u8; 16])));
}
