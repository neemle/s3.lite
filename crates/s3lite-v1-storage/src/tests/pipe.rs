use crate::pipe::{AsyncChunks, SyncChunks, channel, pump_in, pump_out};
use std::io::{Error, ErrorKind, Read};
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};

/// A reader that gives its bytes and then fails.
struct Failing<'a>(&'a [u8]);

impl Read for Failing<'_> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.0.is_empty() {
            return Err(Error::from(ErrorKind::BrokenPipe));
        }
        Read::read(&mut self.0, out)
    }
}

impl AsyncRead for Failing<'_> {
    fn poll_read(mut self: Pin<&mut Self>, _: &mut Context<'_>, out: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        if self.0.is_empty() {
            return Poll::Ready(Err(Error::from(ErrorKind::BrokenPipe)));
        }
        let mut space = vec![0; out.remaining()];
        let count = Read::read(&mut self.0, &mut space).unwrap();
        out.put_slice(&space[..count]);
        Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn bytes_cross_from_a_blocking_reader_to_an_async_one() {
    let (tx, rx) = channel();
    let pump = tokio::task::spawn_blocking(move || pump_out(std::io::Cursor::new(vec![7_u8; 200_000]), &tx));
    let mut bytes = Vec::new();
    AsyncChunks::new(rx).read_to_end(&mut bytes).await.unwrap();
    pump.await.unwrap();
    assert_eq!(bytes, vec![7_u8; 200_000]);
}

#[tokio::test]
async fn a_failure_of_the_blocking_reader_reaches_the_async_one() {
    let (tx, rx) = channel();
    let pump = tokio::task::spawn_blocking(move || pump_out(Failing(b"abc"), &tx));
    let mut bytes = Vec::new();
    let error = AsyncChunks::new(rx).read_to_end(&mut bytes).await.unwrap_err();
    pump.await.unwrap();
    assert_eq!((bytes, error.kind()), (b"abc".to_vec(), ErrorKind::BrokenPipe));
}

#[tokio::test]
async fn a_blocking_reader_stops_when_nobody_takes_its_bytes() {
    let (tx, rx) = channel();
    drop(rx);
    tokio::task::spawn_blocking(move || pump_out(std::io::Cursor::new(vec![1_u8; 100]), &tx)).await.unwrap();
}

#[test]
fn an_async_reader_that_has_nothing_yet_is_pending() {
    let (tx, rx) = channel();
    let mut reader = AsyncChunks::new(rx);
    let mut space = [0_u8; 4];
    let mut out = ReadBuf::new(&mut space);
    let mut cx = Context::from_waker(Waker::noop());
    assert!(Pin::new(&mut reader).poll_read(&mut cx, &mut out).is_pending());
    drop(tx);
}

#[tokio::test]
async fn bytes_cross_from_an_async_reader_to_a_blocking_one() {
    let (tx, rx) = channel();
    let reader = tokio::task::spawn_blocking(move || {
        let mut bytes = Vec::new();
        SyncChunks::new(rx).read_to_end(&mut bytes).map(|_| bytes)
    });
    let mut source: &[u8] = &[9_u8; 200_000];
    pump_in(&mut source, tx).await;
    assert_eq!(reader.await.unwrap().unwrap(), vec![9_u8; 200_000]);
}

#[tokio::test]
async fn a_failure_of_the_async_reader_reaches_the_blocking_one() {
    let (tx, rx) = channel();
    let reader = tokio::task::spawn_blocking(move || {
        let mut bytes = Vec::new();
        let error = SyncChunks::new(rx).read_to_end(&mut bytes).unwrap_err();
        (bytes, error.kind())
    });
    pump_in(&mut Failing(b"abc"), tx).await;
    assert_eq!(reader.await.unwrap(), (b"abc".to_vec(), ErrorKind::BrokenPipe));
}

#[tokio::test]
async fn an_async_reader_stops_when_nobody_takes_its_bytes() {
    let (tx, rx) = channel();
    drop(rx);
    let mut source: &[u8] = &[1_u8; 100];
    pump_in(&mut source, tx).await;
}
