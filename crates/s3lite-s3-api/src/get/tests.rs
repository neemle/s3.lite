use super::closing::Closing;
use super::gate::Gate;
use super::*;
use bytes::Bytes;
use futures::StreamExt;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::readers::GetObjectReader;
use s3s::{S3Error, S3ErrorCode};
use std::sync::{
    Arc, Once,
    atomic::{AtomicUsize, Ordering},
};
use std::task::Poll;
use tokio::sync::mpsc;

#[tokio::test]
async fn a_read_that_fails_at_once_is_an_error() {
    let (sender, receiver) = mpsc::channel(4);
    sender
        .send(Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "reader ended before its first block",
        )))
        .await
        .unwrap();
    let error = after_first_block(receiver).await.err().expect("first read failed");
    assert_eq!(error.kind(), std::io::ErrorKind::UnexpectedEof);
    assert_eq!(error.to_string(), "reader ended before its first block");
}

#[tokio::test]
async fn the_first_block_stays_in_front_of_the_rest() {
    let (sender, receiver) = mpsc::channel(4);
    sender.send(Ok(Bytes::from_static(b"ab"))).await.unwrap();
    sender.send(Err(std::io::Error::other("lost shard"))).await.unwrap();
    drop(sender);
    let items: Vec<_> = after_first_block(receiver).await.unwrap().collect().await;
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].as_ref().unwrap(), &Bytes::from_static(b"ab"));
    let error = items[1].as_ref().unwrap_err();
    assert_eq!(error.to_string(), "lost shard");
}

#[tokio::test]
async fn an_empty_object_is_an_empty_stream() {
    let (sender, receiver) = mpsc::channel::<Result<Bytes, std::io::Error>>(4);
    drop(sender);
    assert_eq!(after_first_block(receiver).await.unwrap().count().await, 0);
}

#[tokio::test]
async fn later_blocks_arrive_in_order_and_the_stream_ends_when_the_writer_closes() {
    let (sender, receiver) = mpsc::channel(1);
    let mut first_block = std::pin::pin!(after_first_block(receiver));
    assert!(matches!(futures::poll!(&mut first_block), Poll::Pending));

    sender.send(Ok(Bytes::from_static(b"part one"))).await.unwrap();
    let stream = first_block.await.unwrap();
    let mut stream = std::pin::pin!(stream);
    assert_eq!(stream.next().await.unwrap().unwrap().as_ref(), b"part one");
    assert!(matches!(futures::poll!(stream.next()), Poll::Pending));

    sender.send(Ok(Bytes::from_static(b"part two"))).await.unwrap();
    drop(sender);
    assert_eq!(stream.next().await.unwrap().unwrap().as_ref(), b"part two");
    assert!(stream.next().await.is_none());
}

fn reader(cleanups: &Arc<AtomicUsize>) -> GetObjectReader {
    let cleanups = Arc::clone(cleanups);
    GetObjectReader {
        reader: Box::new(&b"data"[..]),
        obj_info: ObjectInfo {
            bucket: "photos".into(),
            name: "cover.jpg".into(),
            size: 4,
            ..Default::default()
        },
        clean_up_fns: vec![Box::new(move || {
            cleanups.fetch_add(1, Ordering::Relaxed);
        })],
        once: Once::new(),
    }
}

#[test]
fn dropping_a_guard_that_still_owns_the_reader_runs_cleanup() {
    let cleanups = Arc::new(AtomicUsize::new(0));
    let guard = Closing(Some(reader(&cleanups)));
    let info = guard.info();
    assert_eq!(
        (info.bucket.as_str(), info.name.as_str(), info.size),
        ("photos", "cover.jpg", 4)
    );
    assert_eq!(cleanups.load(Ordering::Relaxed), 0);
    drop(guard);
    assert_eq!(cleanups.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn taking_the_reader_transfers_cleanup_to_the_body_owner() {
    use tokio::io::AsyncReadExt;

    let cleanups = Arc::new(AtomicUsize::new(0));
    let mut guard = Closing(Some(reader(&cleanups)));
    let mut reader = guard.take().expect("body takes the opened reader");
    assert!(guard.take().is_none());
    assert!(guard.info().name.is_empty());
    drop(guard);
    assert_eq!(cleanups.load(Ordering::Relaxed), 0);

    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).await.unwrap();
    assert_eq!(bytes, b"data");
    reader.close().unwrap();
    reader.close().unwrap();
    assert_eq!(cleanups.load(Ordering::Relaxed), 1);
}

#[test]
fn the_open_verdict_is_consumed_once_and_does_not_consume_the_stored_tags() {
    let gate = Gate::default();
    assert_eq!(gate.tags(), None);
    assert!(gate.take_verdict().is_none());

    gate.set(
        "category=cover".into(),
        Some(S3Error::with_message(
            S3ErrorCode::PreconditionFailed,
            "The object has changed",
        )),
    );
    let verdict = gate
        .take_verdict()
        .expect("the object did not satisfy the precondition");
    assert_eq!(verdict.code(), &S3ErrorCode::PreconditionFailed);
    assert_eq!(verdict.message(), Some("The object has changed"));
    assert!(gate.take_verdict().is_none());
    assert_eq!(gate.tags().as_deref(), Some("category=cover"));

    gate.set(String::new(), None);
    assert_eq!(gate.tags().as_deref(), Some(""));
    assert!(gate.take_verdict().is_none());
}
