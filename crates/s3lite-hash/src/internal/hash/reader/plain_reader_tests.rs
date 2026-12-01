//! A plain io.Reader that is neither a hash.Reader nor an etag.Tagger.
use super::*;

#[test]
fn a_plain_reader_hands_the_bytes_of_its_source_to_the_caller() {
    let mut reader = PlainReader(Box::new(std::io::Cursor::new(b"abc".to_vec())));
    let mut buffer = [0u8; 4];
    assert_eq!(reader.read(&mut buffer).unwrap(), 3);
    assert_eq!(&buffer[..3], b"abc");
    assert_eq!(reader.read(&mut buffer).unwrap(), 0);
}