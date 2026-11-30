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

#[tokio::test]
async fn the_replication_adapter_streams_the_get_reader_and_leaves_cleanup_with_its_owner() {
    use super::GrAsyncRead;
    use s3lite_types::reloc::readers::GetObjectReader;
    use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
    use tokio::io::AsyncReadExt;

    let cleaned = Arc::new(AtomicBool::new(false));
    let observe_cleanup = cleaned.clone();
    let mut source = GetObjectReader {
        reader: Box::new(std::io::Cursor::new(b"weekly backup\n")),
        obj_info: Default::default(),
        clean_up_fns: vec![Box::new(move || observe_cleanup.store(true, Ordering::SeqCst))],
        once: std::sync::Once::new(),
    };
    let mut bytes = Vec::new();
    GrAsyncRead::new(&mut source).read_to_end(&mut bytes).await.unwrap();
    assert_eq!(bytes, b"weekly backup\n");
    assert!(!cleaned.load(Ordering::SeqCst));
    source.close().unwrap();
    assert!(cleaned.load(Ordering::SeqCst));
}
