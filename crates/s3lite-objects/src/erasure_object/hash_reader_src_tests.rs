//! The synchronous `Read` view of a hash reader shared by the request body, the raw reader and
//! the checksum reader: it must hand out the whole body in order.
use crate::erasure_object::HashReaderSrc;
use crate::internal::hash;
use s3lite_ctx::Ctx;
use std::io::{Cursor, Read};
use std::sync::Arc;

#[test]
fn the_sync_view_of_a_hash_reader_hands_out_the_whole_body() {
    let content = b"the report body, read in small pieces".to_vec();
    let reader = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(Cursor::new(content.clone())))),
        hash::Options { size: content.len() as i64, actual_size: content.len() as i64, ..Default::default() },
    )
    .unwrap();

    let mut source = HashReaderSrc(Arc::new(reader));
    let mut read = Vec::new();
    let mut chunk = [0u8; 6];
    loop {
        let filled = source.read(&mut chunk).unwrap();
        if filled == 0 {
            break;
        }
        read.extend_from_slice(&chunk[..filled]);
    }

    assert_eq!(read, content, "the shared reader is read to the end through the sync view");
}
