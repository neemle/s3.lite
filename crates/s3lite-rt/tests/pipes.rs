//! The pipe between a producing task and a reader, and the reader that reads ahead.

use std::io::{self, ErrorKind, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use s3lite_rt::io::{ReadAhead, pipe, read_all, spawn_pipe};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::oneshot;

#[tokio::test]
async fn what_is_written_is_read_until_the_shutdown() {
    let (mut reader, mut writer) = pipe(0);
    let producing = tokio::spawn(async move {
        assert_eq!(writer.write(b"").await.expect("nothing"), 0);
        writer.write_all(b"one ").await.expect("written");
        writer.write_all(b"two").await.expect("written");
        writer.flush().await.expect("flushed");
        writer.shutdown().await.expect("shut down");
    });
    assert_eq!(read_all(&mut reader).await.expect("read"), b"one two");
    producing.await.expect("produced");
}

#[tokio::test]
async fn the_failure_of_the_producer_reaches_the_reader() {
    let (mut reader, handle) = spawn_pipe(2, |writer| {
        Box::pin(async move {
            writer.write_all(b"part").await?;
            Err(io::Error::from(ErrorKind::InvalidData))
        })
    });
    let mut part = [0u8; 4];
    reader.read_exact(&mut part).await.expect("the part");
    let failed = read_all(&mut reader).await.expect_err("the failure");
    assert_eq!((&part, failed.kind()), (b"part", ErrorKind::InvalidData));
    tokio::task::spawn_blocking(move || handle.close_and_wait())
        .await
        .expect("waited");
}

#[tokio::test]
async fn a_closed_pipe_stops_both_sides() {
    let (mut reader, mut writer) = pipe(1);
    let handle = reader.handle();
    let (pending, seen) = oneshot::channel();
    let waiting = tokio::spawn(async move {
        let mut read = std::pin::pin!(reader.read_u8());
        assert!(futures::poll!(read.as_mut()).is_pending());
        pending.send(()).expect("the test waits");
        read.await
    });
    // the reader has polled and found nothing: only the close can wake it
    seen.await.expect("the reader waits");
    handle.clone().close();
    let woken = tokio::time::timeout(Duration::from_secs(5), waiting).await;
    let ended = woken.expect("woken").expect("read").expect_err("closed");
    assert_eq!(
        (ended.kind(), ended.to_string()),
        (ErrorKind::BrokenPipe, "pipe closed".to_string())
    );
    let refused = writer.write_all(b"late").await.expect_err("no reader");
    assert_eq!(refused.kind(), ErrorKind::BrokenPipe);
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_waits_for_the_writer_to_be_gone() {
    let (reader, writer) = pipe(1);
    let handle = reader.handle();
    let dropped = Arc::new(AtomicBool::new(false));
    let seen = dropped.clone();
    let (calling, called) = oneshot::channel();
    let closing = tokio::task::spawn_blocking(move || {
        calling.send(()).expect("the test waits");
        handle.close_and_wait();
        seen.load(Ordering::SeqCst)
    });
    called.await.expect("closing");
    tokio::time::sleep(Duration::from_millis(100)).await;
    dropped.store(true, Ordering::SeqCst);
    drop(writer);
    let closed = tokio::time::timeout(Duration::from_secs(5), closing).await;
    let after_the_writer = closed.expect("the writer is gone").expect("closed");
    assert!(after_the_writer, "closing returned while the writer was there");
}

/// A plain reader that is interrupted once, then gives its bytes, then fails or ends.
struct Source {
    data: &'static [u8],
    interrupted: bool,
    fails: bool,
}

impl Read for Source {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if !std::mem::replace(&mut self.interrupted, true) {
            return Err(ErrorKind::Interrupted.into());
        }
        if self.data.is_empty() && self.fails {
            return Err(ErrorKind::InvalidData.into());
        }
        Read::read(&mut self.data, buffer)
    }
}

#[tokio::test]
async fn reading_ahead_gives_every_byte_and_the_failure_after_them() {
    let mut ahead = ReadAhead::spawn_async(&b"abcdefghij"[..], 3, 4);
    let mut two = [0u8; 2];
    ahead.read_exact(&mut two).await.expect("two");
    assert_eq!(
        (two, read_all(&mut ahead).await.expect("the rest")),
        (*b"ab", b"cdefghij".to_vec())
    );
    assert_eq!(read_all(&mut ahead).await.expect("ended"), b"");
    for fails in [false, true] {
        let source = Source {
            data: b"blocking source",
            interrupted: false,
            fails,
        };
        let mut ahead = ReadAhead::spawn_blocking(source, 2, 4);
        let mut bytes = vec![0u8; 15];
        ahead.read_exact(&mut bytes).await.expect("every byte");
        assert_eq!(bytes, b"blocking source");
        let end = read_all(&mut ahead).await.map_err(|error| error.kind());
        assert_eq!(end.err(), fails.then_some(ErrorKind::InvalidData));
    }
}

#[tokio::test]
async fn a_failing_source_read_ahead_fails_once_and_a_dropped_one_stops() {
    let (reader, mut writer) = pipe(1);
    let mut ahead = ReadAhead::spawn_async(reader, 2, 8);
    writer.write_all(b"some").await.expect("written");
    writer.finisher().finish(Some(ErrorKind::TimedOut.into())).await;
    let mut some = [0u8; 4];
    ahead.read_exact(&mut some).await.expect("the bytes before the failure");
    assert_eq!(
        ahead.read_u8().await.expect_err("the failure").kind(),
        ErrorKind::TimedOut
    );
    assert_eq!(read_all(&mut ahead).await.expect("nothing more"), b"");
    let (reader, mut writer) = pipe(1);
    drop(ReadAhead::spawn_async(reader, 1, 8));
    // the task that read ahead is gone and the pipe with it
    let stopped = async { while writer.write_all(b"x").await.is_ok() {} };
    tokio::time::timeout(Duration::from_secs(5), stopped)
        .await
        .expect("no reader is left");
}
