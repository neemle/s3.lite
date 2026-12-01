use std::io::{Cursor, ErrorKind, Read};

use parking_lot::Mutex;

use super::{BufioErr, bufio_new_reader_size, next_split};
use crate::internal::s3select::as_select_error;

#[test]
fn read_slice_discards_consumed_prefixes_and_reassembles_split_lines() {
    let mut reader = bufio_new_reader_size(Box::new(Cursor::new(b"a\nnext,long,line\nlast")), 6);
    assert_eq!(reader.read_slice(b'\n').0, b"a\n");
    for expected in [b"next,l".as_slice(), b"ong,li"] {
        let (piece, error) = reader.read_slice(b'\n');
        assert_eq!(piece, expected);
        assert!(matches!(error, Some(BufioErr::ErrBufferFull)));
    }
    let (last, error) = reader.read_slice(b'\n');
    assert_eq!(last, b"ne\n");
    assert!(error.is_none());
    let (partial, error) = reader.read_slice(b'\n');
    assert_eq!(partial, b"last");
    let Some(BufioErr::Other(error)) = error else {
        panic!("expected EOF after the final partial line")
    };
    assert!(s3lite_errkit::is_stream_end(&error), "{error:#}");
}

#[test]
fn buffered_read_consumes_pending_bytes_before_reading_the_source_again() {
    let mut reader = bufio_new_reader_size(Box::new(Cursor::new(b"a\n1234")), 4);
    assert_eq!(reader.read_slice(b'\n').0, b"a\n");
    let mut bytes = [0; 4];
    assert_eq!(reader.read(&mut bytes).unwrap(), 2);
    assert_eq!(&bytes[..2], b"12");
    assert_eq!(reader.read(&mut bytes).unwrap(), 2);
    assert_eq!(&bytes[..2], b"34");
    assert_eq!(reader.read(&mut bytes).unwrap(), 0);
}

struct Broken;

impl Read for Broken {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        Err(ErrorKind::ConnectionReset.into())
    }
}

#[test]
fn a_split_propagates_source_errors_with_or_without_prefetch() {
    for skip in [0, 8] {
        let reader = Mutex::new(bufio_new_reader_size(Box::new(Broken), 4));
        let (bytes, error) = next_split(&reader, skip, Vec::new());
        assert!(bytes.is_empty());
        let error = error.unwrap();
        assert_eq!(
            error.downcast_ref::<std::io::Error>().unwrap().kind(),
            ErrorKind::ConnectionReset
        );
    }
}

#[test]
fn oversized_lines_leave_complete_prefetched_rows_in_the_split() {
    let mut bytes = b"early,row\n".to_vec();
    bytes.resize(bytes.len() + (1 << 20) + 1, b'x');
    bytes.push(b'\n');
    let reader = Mutex::new(bufio_new_reader_size(Box::new(Cursor::new(bytes)), 4096));
    let (prefix, error) = next_split(&reader, 24, Vec::new());
    assert_eq!(prefix, b"early,row\n");
    let error = error.unwrap();
    assert_eq!(as_select_error(&error).unwrap().0, "OverMaxRecordSize");
}
