//! The AsyncRead to io.Reader bridge: the read is polled to completion on the calling thread.
use super::*;

#[test]
fn the_adapter_reads_an_async_source_like_a_plain_reader() {
    let mut reader = SyncAdapter(std::io::Cursor::new(b"abc".to_vec()));
    let mut buffer = [0u8; 4];
    assert_eq!(reader.read(&mut buffer).unwrap(), 3);
    assert_eq!(&buffer[..3], b"abc");
    assert_eq!(reader.read(&mut buffer).unwrap(), 0);
}