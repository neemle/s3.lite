//! The etag.Wrap face: the bytes pass through and the ETag comes from the wrapped content.
use super::*;
use std::sync::Arc;

struct FixedTagger(etag::ETag);

impl etag::Tagger for FixedTagger {
    fn e_tag(&self) -> etag::ETag {
        self.0.clone()
    }
}

fn wrapped(content: Option<Arc<dyn etag::Tagger + Send + Sync>>) -> EtagWrapReader {
    EtagWrapReader(etag::wrap(Box::new(std::io::Cursor::new(b"abc".to_vec())), content))
}

#[test]
fn a_wrap_reader_passes_the_bytes_through_and_reports_the_tagger_of_the_content() {
    let mut reader = wrapped(Some(Arc::new(FixedTagger(etag::ETag(vec![3u8; 16])))));
    let mut buffer = [0u8; 4];
    assert_eq!(reader.read(&mut buffer).unwrap(), 3);
    assert_eq!(&buffer[..3], b"abc");
    assert_eq!(reader.tagger_e_tag(), Some(etag::ETag(vec![3u8; 16])));
    assert!(!reader.is_tagger());
}

#[test]
fn a_wrap_reader_without_a_tagger_reports_an_empty_etag() {
    let mut reader = wrapped(None);
    let mut buffer = [0u8; 4];
    assert_eq!(reader.read(&mut buffer).unwrap(), 3);
    assert_eq!(reader.tagger_e_tag(), Some(etag::ETag(Vec::new())));
}