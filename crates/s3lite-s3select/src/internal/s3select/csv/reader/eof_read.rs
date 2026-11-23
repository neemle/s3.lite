use parking_lot::Mutex as PMutex;
use crate::vendor::csvparser as csv;
use crate::internal::s3select::csv::args::{FileHeaderInfo, ReaderArgs};
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::io::Read;
use std::sync::Arc;
use crossbeam_channel::{Receiver, Sender, bounded, select};
use crate::internal::bpool;
use crate::internal::ioutil::IoReadCloser;
use crate::internal::s3select::csv::errors::{
    err_csv_parsing_error, err_invalid_text_encoding_error, err_line_too_long,
    err_over_max_record_size,
};
use crate::internal::s3select::csv::record::Record;
use crate::internal::s3select::csv::recordtransform::RecordTransform;
use s3lite_errkit::Shared;
use crate::internal::s3select::sql;
use crate::internal::s3select::csv::reader::shared_rc::SharedRC;
use crate::internal::s3select::csv::reader::bufio_err::BufioErr;
use crate::internal::s3select::csv::reader::bufio_reader::BufioReader;
use crate::internal::s3select::csv::reader::reader::Reader;
use crate::internal::s3select::csv::reader::new_csv_reader::NewCsvReader;
use crate::internal::s3select::csv::reader::constants::{CSV_SPLIT_SIZE, MAX_CHARS_PER_RECORD};

// csvparser

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

// ---- stand-ins for Go's io / bufio -------------------------------------------------------------
// io.EOF is std::io::ErrorKind::UnexpectedEof (same convention as ioutil::io_ReadFull).

/// io.EOF
pub(crate) fn io_eof() -> Error {
    Error::new(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "EOF"))
}

/// err == io.EOF
pub fn is_eof(err: &Error) -> bool {
    s3lite_errkit::find::<_, std::io::Error>(&err).is_some_and(|error| error.kind() == std::io::ErrorKind::UnexpectedEof)
}

/// bufio.NewReaderSize
pub(crate) fn bufio_new_reader_size(reader: Box<dyn Read + Send>, size: usize) -> BufioReader {
    BufioReader { buf: vec![0u8; size], rd: reader, read_pos: 0, w: 0, err: None }
}

// Read all records until EOF or another error; rows of `dst` are recycled for the result.
pub(super) fn read_all_records(cr: &mut csv::Reader, all: &mut Vec<Vec<String>>) -> Result<()> {
    loop {
        match cr.read_into() {
            Ok(record) => all.push(record),
            Err(err) if is_eof(&err) => return Ok(()),
            Err(err) => return Err(Error::new(err_csv_parsing_error(err))),
        }
    }
}

/// nextSplit (free function form of Reader.nextSplit so that the splitter thread can call it).
pub(crate) fn next_split(rbuf: &PMutex<BufioReader>, skip: usize, destination: Vec<u8>) -> (Vec<u8>, Option<Error>) {
    let mut destination = destination;
    let mut buffer = rbuf.lock();
    destination.resize(skip, 0);
    if skip > 0
        && let Some(err) = read_skipped(&mut buffer, &mut destination)
    {
        return (destination, Some(err));
    }

    // Track how much of the last logical record is already present in the
    // prefetched block so we enforce the 1 MiB record-size limit rather than a
    // smaller implicit block-size limit.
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

// Read until the next line while keeping the last record within the S3
// Select 1 MiB record-size limit.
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

/// NewReader - creates new CSV reader using readCloser.
pub(crate) fn new_reader(read_closer: Box<dyn IoReadCloser + Send>, args: &ReaderArgs) -> Result<Reader> {
    let args = Arc::new(args.clone());
    let read_closer: Arc<PMutex<Box<dyn IoReadCloser + Send>>> = Arc::new(PMutex::new(read_closer));
    let csv_in = delimited_input(&read_closer, &args);

    let (close_tx, close_rx) = bounded::<()>(0);
    drop(close_rx);
    let mut reader = Reader {
        args: args.clone(),
        buf: Arc::new(PMutex::new(bufio_new_reader_size(csv_in, CSV_SPLIT_SIZE * 2))),
        read_closer: read_closer,
        column_names: None,
        name_index_map: None,
        current: Vec::new(),
        records_read: 0,
        input: None,
        queue: None,
        err: None,
        buffer_pool: Arc::new(bpool::Pool::default()),
        csv_dst_pool: Arc::new(bpool::Pool::default()),
        close: Some(close_tx), // make(chan struct{}) - replaced by startReaders
        reader_wg: None,
    };

    reader.start_readers(csv_parser_factory(args))?;
    Ok(reader)
}

// the raw input, with custom record delimiters translated to newlines
fn delimited_input(read_closer: &Arc<PMutex<Box<dyn IoReadCloser + Send>>>, args: &ReaderArgs) -> Box<dyn Read + Send> {
    if args.record_delimiter == "\n" {
        return Box::new(SharedRC(read_closer.clone()));
    }
    Box::new(RecordTransform {
        reader: Box::new(SharedRC(read_closer.clone())),
        record_delimiter: args.record_delimiter.as_bytes().to_vec(),
        one_byte: vec![0u8; args.record_delimiter.len() - 1],
        use_one_byte: false,
    })
}

fn csv_parser_factory(args: Arc<ReaderArgs>) -> NewCsvReader {
    Arc::new(move |input: Vec<u8>| -> csv::Reader {
        let mut ret = csv::new_reader(input);
        ret.comma = args.field_delimiter;
        ret.comment = args.comment_character;
        ret.quote = args.quote_character;
        ret.quote_escape = args.quote_escape_character;
        ret
    })
}
