//! The helpers that move bytes between readers and writers.

use std::io::{self, ErrorKind, Read};
use std::pin::Pin;
use std::task::{Context, Poll};

use s3lite_rt::io::{BlockOnRead, BlockingRead, copy_n, read_all, read_full_or_end};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// A reader and a writer that only fail.
struct Broken;

impl AsyncRead for Broken {
    fn poll_read(self: Pin<&mut Self>, _: &mut Context<'_>, _: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Err(ErrorKind::ConnectionReset.into()))
    }
}

impl AsyncWrite for Broken {
    fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, _: &[u8]) -> Poll<io::Result<usize>> {
        Poll::Ready(Err(ErrorKind::StorageFull.into()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn a_reader_is_read_to_its_end_or_to_a_full_buffer() {
    let data = vec![1u8; 70_000];
    assert_eq!(read_all(&mut data.as_slice()).await.expect("all"), data);
    let mut buffer = [0u8; 4];
    assert_eq!(
        read_full_or_end(&mut b"abcdef".as_slice(), &mut buffer)
            .await
            .expect("full"),
        4
    );
    assert_eq!(&buffer, b"abcd");
    assert_eq!(
        read_full_or_end(&mut b"xy".as_slice(), &mut buffer)
            .await
            .expect("short"),
        2
    );
    let failed = read_full_or_end(&mut Broken, &mut buffer).await.expect_err("broken");
    assert_eq!(failed.kind(), ErrorKind::ConnectionReset);
    assert!(read_all(&mut Broken).await.is_err());
}

#[tokio::test]
async fn a_copy_of_a_number_of_bytes_says_how_far_it_came() {
    let data: Vec<u8> = (0..=250u8).cycle().take(70_000).collect();
    let mut written = Vec::new();
    let (copied, complete) = copy_n(&mut written, &mut data.as_slice(), 66_000).await;
    assert_eq!((copied, complete.expect("copied")), (66_000, true));
    assert_eq!(written, data[..66_000]);
    let (copied, complete) = copy_n(&mut written, &mut b"short".as_slice(), 10).await;
    assert_eq!((copied, complete.expect("an early end")), (5, false));
    let (copied, complete) = copy_n(&mut written, &mut Broken, 1).await;
    assert_eq!(
        (copied, complete.expect_err("the source").kind()),
        (0, ErrorKind::ConnectionReset)
    );
    let (copied, complete) = copy_n(&mut Broken, &mut b"data".as_slice(), 4).await;
    assert_eq!(
        (copied, complete.expect_err("the destination").kind()),
        (0, ErrorKind::StorageFull)
    );
}

#[test]
fn a_reader_of_either_kind_serves_the_other() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let read = runtime.block_on(async { read_all(&mut BlockingRead(b"from a plain reader".as_slice())).await });
    assert_eq!(read.expect("read"), b"from a plain reader");
    let mut text = String::new();
    BlockOnRead(b"from an async reader".as_slice())
        .read_to_string(&mut text)
        .expect("read");
    assert_eq!(text, "from an async reader");
}
