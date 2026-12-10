use crate::internal::grid::connection::Connection;
use crate::internal::grid::*;
use crate::transport_tests::support::server_side;
use s3lite_ctx::Ctx;
use std::time::Duration;

fn fill(connection: &Connection) {
    while connection.out_queue_tx.try_send(Vec::new()).is_ok() {}
}

async fn next_numbered(connection: &Connection, count: usize) -> Vec<u8> {
    let mut seen = Vec::new();
    let mut queue = connection.out_queue_rx.lock().await;
    let collect = async {
        while seen.len() < count {
            let message = queue.recv().await.expect("the out queue is open");
            seen.extend(message.first().copied());
        }
    };
    tokio::time::timeout(Duration::from_secs(30), collect).await.expect("every message arrives");
    seen
}

#[tokio::test]
async fn a_message_that_finds_room_does_not_overtake_the_ones_that_wait() {
    let (manager, connection) = server_side();
    fill(&connection);
    let ctx = Ctx::background();
    connection.send_sync(&ctx, vec![1]);
    connection.send_sync(&ctx, vec![2]);
    connection.out_queue_rx.lock().await.try_recv().expect("a queued message");
    connection.send_sync(&ctx, vec![3]);
    tokio::task::yield_now().await;
    connection.out_queue_rx.lock().await.try_recv().expect("a queued message");
    connection.send_sync(&ctx, vec![4]);

    assert_eq!(next_numbered(&connection, 4).await, [1, 2, 3, 4]);

    connection.send_sync(&ctx, vec![5]);
    assert_eq!(next_numbered(&connection, 1).await, [5]);
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test]
async fn an_awaited_send_keeps_its_place_behind_the_waiting_messages() {
    let (manager, connection) = server_side();
    fill(&connection);
    let ctx = Ctx::background();
    connection.send_sync(&ctx, vec![1]);
    connection.send_sync(&ctx, vec![2]);
    let sender = connection.clone();
    let awaited = tokio::spawn(async move { sender.send(&Ctx::background(), vec![3]).await });
    tokio::task::yield_now().await;
    assert!(!awaited.is_finished(), "an awaited send holds its caller while the queue is full");

    assert_eq!(next_numbered(&connection, 3).await, [1, 2, 3]);

    awaited.await.unwrap();
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test]
async fn an_awaited_send_stops_waiting_when_its_caller_goes_away() {
    let (manager, connection) = server_side();
    fill(&connection);
    connection.send_sync(&Ctx::background(), vec![1]);
    let ctx = Ctx::background().child();
    let (sender, waiting) = (connection.clone(), ctx.clone());
    let awaited = tokio::spawn(async move { sender.send(&waiting, vec![2]).await });
    tokio::task::yield_now().await;
    ctx.cancel();
    tokio::time::timeout(Duration::from_secs(30), awaited).await.expect("the send ends").unwrap();

    connection.send_sync(&Ctx::background(), vec![3]);
    assert_eq!(next_numbered(&connection, 2).await, [1, 3]);
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}
