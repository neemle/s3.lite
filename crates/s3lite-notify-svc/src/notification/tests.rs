//! The forwarding of a peer stream: it carries the items, and it ends with the stream or with the context, whichever comes first.
use super::peer_notification::forward_channel;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;

#[tokio::test]
async fn the_items_of_a_stream_are_carried_until_the_stream_ends() {
    let (from_tx, from_rx) = mpsc::channel::<u32>(4);
    let (to_tx, mut to_rx) = mpsc::channel::<u32>(4);
    for item in [1, 2, 3] {
        from_tx.send(item).await.unwrap();
    }
    drop(from_tx);
    forward_channel(Ctx::background(), from_rx, to_tx).await;
    let mut carried = Vec::new();
    while let Some(item) = to_rx.recv().await {
        carried.push(item);
    }
    assert_eq!(carried, [1, 2, 3]);
}

#[tokio::test]
async fn a_context_that_is_done_ends_the_wait_for_the_next_item() {
    let (_from_tx, from_rx) = mpsc::channel::<u32>(4);
    let (to_tx, _to_rx) = mpsc::channel::<u32>(4);
    let ctx = Ctx::background().child();
    ctx.cancel();
    forward_channel(ctx, from_rx, to_tx).await;
}

#[tokio::test]
async fn a_context_that_is_done_ends_the_wait_for_room_to_send() {
    let (from_tx, from_rx) = mpsc::channel::<u32>(4);
    let (to_tx, _to_rx) = mpsc::channel::<u32>(1);
    let ctx = Ctx::background().child();
    let forwarding = tokio::spawn(forward_channel(ctx.clone(), from_rx, to_tx));
    // the first item fills the target, the second waits for room: both have left the stream when it has all its room again
    from_tx.send(1).await.unwrap();
    from_tx.send(2).await.unwrap();
    while from_tx.capacity() != 4 {
        tokio::task::yield_now().await;
    }
    ctx.cancel();
    forwarding.await.unwrap();
}
