//! The part of an object that is read from a source that fails.
use super::part_reader::PartReader;
use std::io::Read;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, ReadBuf};

struct Failing;

impl AsyncRead for Failing {
    fn poll_read(self: Pin<&mut Self>, _: &mut Context<'_>, _: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Err(std::io::Error::other("the source failed")))
    }
}

#[tokio::test]
async fn a_part_whose_source_fails_is_an_error_of_the_read() {
    let mut source = Failing;
    let mut part = PartReader::new(&mut source, 10);
    let mut buffer = [0u8; 4];
    let error = part.read(&mut buffer).unwrap_err();
    assert_eq!(error.to_string(), "the source failed");
}
