use parking_lot::Mutex as PMutex;
use crate::internal::s3select::json::errors::{err_json_parsing_error, err_line_too_long, err_over_max_record_size};
use crate::internal::s3select::json::record::Record;
use crate::prelude::{Error, Result};
use std::io::Read;
use std::sync::Arc;
use crossbeam_channel::{Receiver, Sender, bounded, select};
use crate::internal::bpool;
use crate::internal::ioutil::IoReadCloser;
use crate::internal::s3select::csv::{BufioErr, BufioReader, bufio_new_reader_size, io_eof};
use crate::internal::s3select::{jstream, sql};
use crate::internal::s3select::json::preader::shared_rc::SharedRC;
use crate::internal::s3select::json::preader::p_reader::PReader;
use crate::internal::s3select::json::preader::constants::{JSON_SPLIT_SIZE, MAX_CHARS_PER_RECORD};

/// nextSplit (free function form of PReader.nextSplit so that the splitter thread can call it).
pub(crate) fn next_split(rbuf: &PMutex<BufioReader>, skip: usize, destination: Vec<u8>) -> (Vec<u8>, Option<Error>) {
    let mut destination = destination;
    let mut buffer = rbuf.lock();
    destination.resize(skip, 0);
    if let Some(err) = read_skipped(&mut buffer, &mut destination) {
        return (destination, Some(err));
    }

    let mut tail_len = destination.len();
    if let Some(i) = destination.iter().rposition(|&byte| byte == b'\n') {
        tail_len = destination.len() - i - 1;
    }
    // (the block is smaller than the 1 MiB limit of a record: the limit is checked on the rest of the record)
    read_until_newline(&mut buffer, destination, tail_len)
}

// fills `dst` (already sized to the number of bytes to skip) from the input; an EOF after some
// but not all bytes is reported as io.EOF.
fn read_skipped(buffer: &mut BufioReader, destination: &mut Vec<u8>) -> Option<Error> {
    // io.ReadFull(r.buf, dst)
    let (n, err) = crate::internal::ioutil::io_read_full(buffer, &mut destination[..]);
    destination.truncate(n);
    let err = err?;
    // If an EOF happens after reading some but not all the bytes,
    // ReadFull returns ErrUnexpectedEOF; io.EOF and io.ErrUnexpectedEOF are both
    // reported as io.EOF here (see io_ReadFull) and handled identically below.
    if err.kind() == std::io::ErrorKind::UnexpectedEof {
        return Some(io_eof());
    }
    Some(Error::new(err))
}

// the last record exceeds the S3 Select record-size limit: drop its partial bytes
fn record_too_long(mut destination: Vec<u8>, tail_start: usize) -> (Vec<u8>, Option<Error>) {
    destination.truncate(tail_start);
    (destination, Some(Error::new(err_over_max_record_size(err_line_too_long()))))
}

// Reads until the next line while keeping the last record within the record-size limit.
fn read_until_newline(buffer: &mut BufioReader, mut destination: Vec<u8>, mut tail_len: usize) -> (Vec<u8>, Option<Error>) {
    let tail_start = destination.len() - tail_len;
    loop {
        let (in_, err) = buffer.read_slice(b'\n');
        // the delimiter itself does not count when the line is complete
        let line_len = if err.is_none() { in_.len() - 1 } else { in_.len() };
        if tail_len + line_len > MAX_CHARS_PER_RECORD {
            return record_too_long(destination, tail_start);
        }
        destination.extend_from_slice(&in_);
        match err {
            None => return (destination, None),
            Some(BufioErr::ErrBufferFull) => tail_len += in_.len(),
            Some(BufioErr::Other(err)) => return (destination, Some(err)),
        }
    }
}

/// NewPReader - creates new parallel JSON reader using readCloser.
/// Should only be used for LINES types.
pub(crate) fn new_p_reader(read_closer: Box<dyn IoReadCloser + Send>) -> PReader {
    let read_closer: Arc<PMutex<Box<dyn IoReadCloser + Send>>> = Arc::new(PMutex::new(read_closer));
    let mut reader = PReader {
        buf: Arc::new(PMutex::new(bufio_new_reader_size(Box::new(SharedRC(read_closer.clone())), JSON_SPLIT_SIZE * 2))),
        read_closer: read_closer,
        current: Vec::new(),
        records_read: 0,
        input: None,
        queue: None,
        err: None,
        buffer_pool: Arc::new(bpool::Pool::default()),
        kv_dst_pool: Arc::new(bpool::Pool::default()),
        close: None, // make(chan struct{}) - created by startReaders
        reader_wg: None,
    };
    reader.start_readers();
    reader
}
