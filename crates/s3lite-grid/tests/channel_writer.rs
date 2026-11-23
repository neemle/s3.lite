//! The writer that turns writes into messages on a channel, and the deadline limits of a call.
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::{connection, grid, setup_test_grid, writer_to_channel};
use base64::Engine as _;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;

#[tokio::test]
async fn writes_arrive_as_messages_in_order() {
    let (tx, mut rx) = mpsc::channel(8);
    let mut writer = writer_to_channel(Ctx::background(), tx);
    assert_eq!(writer.write_from(b"first").await.unwrap(), 5);
    writer.write_all(b"second").await.unwrap();
    writer.flush().await.unwrap();
    writer.shutdown().await.unwrap();
    assert_eq!(rx.recv().await.unwrap(), b"first");
    assert_eq!(rx.recv().await.unwrap(), b"second");
}

#[tokio::test]
async fn a_slow_reader_holds_the_writer_back_without_losing_data() {
    let (tx, mut rx) = mpsc::channel(1);
    let mut writer = writer_to_channel(Ctx::background(), tx);
    let reader = tokio::spawn(async move {
        let mut got = vec![];
        while let Some(message) = rx.recv().await {
            tokio::time::sleep(Duration::from_millis(20)).await;
            got.push(message);
        }
        got
    });
    for chunk in ["a", "b", "c", "d"] {
        writer.write_all(chunk.as_bytes()).await.unwrap();
    }
    assert_eq!(writer.write_from(b"e").await.unwrap(), 1);
    drop(writer);
    assert_eq!(reader.await.unwrap(), vec![b"a".to_vec(), b"b".to_vec(), b"c".to_vec(), b"d".to_vec(), b"e".to_vec()]);
}

#[tokio::test]
async fn a_closed_channel_and_an_ended_context_fail_the_writes() {
    let (tx, rx) = mpsc::channel(1);
    drop(rx);
    let mut writer = writer_to_channel(Ctx::background(), tx);
    assert_eq!(writer.write_from(b"x").await.unwrap_err().to_string(), "channel closed");
    assert_eq!(writer.write_all(b"x").await.unwrap_err().kind(), std::io::ErrorKind::BrokenPipe);

    let (tx, _rx) = mpsc::channel(1);
    let ctx = Ctx::background().child();
    let mut writer = writer_to_channel(ctx.clone(), tx);
    writer.write_all(b"fills the channel").await.unwrap();
    // the channel is full: the blocked write ends with the context
    let blocked = ctx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        blocked.cancel();
    });
    assert_eq!(writer.write_from(b"blocked").await.unwrap_err().to_string(), "context canceled");
    // and once it has ended, writes are refused at once
    assert_eq!(writer.write_all(b"late").await.unwrap_err().to_string(), "context canceled");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_deadline_a_call_carries_is_cut_to_what_the_wire_can_hold() {
    let grid = setup_test_grid(2).await.unwrap();
    let connection = grid.managers[0].connection(&grid.hosts[1]).unwrap();
    let client = connection.new_mux_client(Ctx::background().with_timeout(Duration::from_secs(100 * 24 * 3600))).unwrap();
    assert_eq!(*client.deadline.lock(), Duration::from_millis(u32::MAX as u64));
    let short = connection.new_mux_client(Ctx::background().with_timeout(Duration::from_secs(60))).unwrap();
    assert!(*short.deadline.lock() > Duration::from_secs(50) && *short.deadline.lock() <= Duration::from_secs(60));
    grid.cleanup();
}
