//! The io.Reader to AsyncRead bridge: bytes and errors both go straight through.
use super::*;
use tokio::io::AsyncReadExt;

struct BrokenSource;

impl Read for BrokenSource {
    fn read(&mut self, _buffer: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("the source is down"))
    }
}

#[tokio::test]
async fn the_adapter_gives_the_bytes_of_a_plain_source_to_an_async_reader() {
    let mut adapter = AsyncAdapter(std::io::Cursor::new(b"abc".to_vec()));
    let mut got = Vec::new();
    adapter.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, b"abc");
}

#[tokio::test]
async fn the_adapter_gives_the_error_of_a_plain_source_to_an_async_reader() {
    let mut adapter = AsyncAdapter(BrokenSource);
    let error = adapter.read_to_end(&mut Vec::new()).await.unwrap_err();
    assert_eq!(error.to_string(), "the source is down");
}