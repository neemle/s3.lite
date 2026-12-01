//! One source, two handles: the same reader is read through the limit and asked for its ETag.
use super::*;
use crate::internal::hash::reader::{AnyReader, EtagReader, PlainReader};
use etag::Tagger;
use md5::Digest;

fn shared(source: PlainReader) -> SharedAny {
    let boxed: Arc<PMutex<Box<dyn AnyReader>>> = Arc::new(PMutex::new(Box::new(source)));
    SharedAny(boxed)
}

#[test]
fn a_shared_handle_reads_from_the_source_it_shares() {
    let mut handle = shared(PlainReader(Box::new(std::io::Cursor::new(b"abc".to_vec()))));
    let mut buffer = [0u8; 4];
    assert_eq!(handle.read(&mut buffer).unwrap(), 3);
    assert_eq!(&buffer[..3], b"abc");
}

#[test]
fn a_shared_handle_reports_the_tag_that_its_source_computed() {
    let inner = etag::new_reader(
        tokio_util::sync::CancellationToken::new(),
        Box::new(std::io::Cursor::new(b"abc".to_vec())),
        etag::ETag(Vec::new()),
        &[],
    );
    let mut tagging = SharedAny(Arc::new(PMutex::new(Box::new(EtagReader(inner)) as Box<dyn AnyReader>)));
    let mut buffer = [0u8; 4];
    assert_eq!(tagging.read(&mut buffer).unwrap(), 3);
    assert_eq!(&buffer[..3], b"abc");

    let mut hasher = md5::Md5::new();
    hasher.update(b"abc");
    assert_eq!(tagging.e_tag(), etag::ETag(hasher.finalize().to_vec()));
}

#[test]
fn a_shared_handle_over_a_source_that_does_not_tag_reports_an_empty_etag() {
    let handle = shared(PlainReader(Box::new(std::io::Cursor::new(b"abc".to_vec()))));
    assert_eq!(handle.e_tag(), etag::ETag(Vec::new()));
}