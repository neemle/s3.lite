//! Reading an AnyReader source through the plain io.Reader view.
use super::*;
use crate::internal::hash::reader::PlainReader;

#[test]
fn a_plain_reader2_reads_through_any_any_reader_source() {
    let source = PlainReader(Box::new(std::io::Cursor::new(b"abc".to_vec())));
    let mut reader = PlainReader2(Box::new(source));
    let mut buffer = [0u8; 4];
    assert_eq!(reader.read(&mut buffer).unwrap(), 3);
    assert_eq!(&buffer[..3], b"abc");
    assert_eq!(reader.read(&mut buffer).unwrap(), 0);
}