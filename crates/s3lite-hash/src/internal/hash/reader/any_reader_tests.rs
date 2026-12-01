//! The answers a source gives when it is neither a hash.Reader nor an etag.Tagger.
use super::*;
use crate::internal::hash::reader::PlainReader;

#[test]
fn a_plain_source_is_neither_a_tagger_nor_a_hash_reader() {
    let mut reader = PlainReader(Box::new(std::io::Cursor::new(b"abc".to_vec())));
    assert!(!reader.is_tagger());
    assert!(reader.tagger_e_tag().is_none());
    assert!(reader.take_hash_reader().is_none());
}