//! The shared handle on a hash.Reader: the same bytes through io::Read and through tokio::io::AsyncRead.
use super::*;
use crate::internal::hash::reader::{create_reader, Options, PlainReader};
use tokio_util::sync::CancellationToken;

fn reader(content: &[u8], size: i64) -> Arc<Reader> {
    let source = PlainReader(Box::new(std::io::Cursor::new(content.to_vec())));
    Arc::new(create_reader(CancellationToken::new(), Box::new(source), &Options { size, actual_size: -1, ..Default::default() }).expect("a plain source"))
}

#[test]
fn the_shared_handle_reads_the_reader_it_wraps() {
    let mut handle = ArcReaderIo(reader(b"abc", -1));
    let mut got = Vec::new();
    std::io::Read::read_to_end(&mut handle, &mut got).expect("the plain read");
    assert_eq!(got, b"abc", "the handle reads through the shared reader");
}

#[test]
fn the_shared_handle_is_also_an_async_reader() {
    let mut handle = ArcReaderIo(reader(b"abc", -1));
    let mut got = Vec::new();
    s3lite_rt::block_on(tokio::io::AsyncReadExt::read_to_end(&mut handle, &mut got)).expect("the async read");
    assert_eq!(got, b"abc");
}

#[test]
fn the_failure_of_the_reader_is_handed_to_the_async_caller() {
    let mut handle = ArcReaderIo(reader(b"abcdef", 2));
    let mut got = Vec::new();
    let error = s3lite_rt::block_on(tokio::io::AsyncReadExt::read_to_end(&mut handle, &mut got)).err().expect("six bytes for an announced two");
    assert_eq!(error.to_string(), "input provided more bytes than specified", "the async caller sees the same refusal");
    assert_eq!(got, b"", "the over-long read is refused before a single byte is handed over");
}