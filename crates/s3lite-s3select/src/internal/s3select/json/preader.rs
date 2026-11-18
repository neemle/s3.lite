//! PORT OF go-src/internal/s3select/json/preader.go (266 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::io::Read;
use std::sync::Arc;

use crossbeam_channel::{bounded, select, Receiver, Sender};
use parking_lot::Mutex as PMutex;

use crate::internal::bpool;
use crate::internal::ioutil::IoReadCloser;
use crate::internal::s3select::csv::{BufioErr, bufio_new_reader_size, BufioReader, io_eof};
use crate::internal::s3select::jstream;
use crate::internal::s3select::sql;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// Shared handle to the raw input.
struct SharedRC(Arc<PMutex<Box<dyn IoReadCloser + Send>>>);

impl Read for SharedRC {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.lock().read(buffer)
    }
}

/// PReader - JSON record reader for S3Select.
/// Operates concurrently on line-delimited JSON.
pub struct PReader {
    read_closer: Arc<PMutex<Box<dyn IoReadCloser + Send>>>, // raw input
    buf: Arc<PMutex<BufioReader>>,                         // input to the splitter
    current: Vec<jstream::KVS>,                             // current block of results to be returned
    records_read: usize,                                     // number of records read in current slice
    input: Option<Receiver<Arc<QueueItem>>>,                // input for workers
    queue: Option<Receiver<Arc<QueueItem>>>,                // output from workers in order
    err: Option<s3lite_errkit::Shared>,                     // global error state, only touched by Reader.Read
    buffer_pool: Arc<bpool::Pool<Vec<u8>>>,                  // pool of []byte objects for input
    kv_dst_pool: Arc<bpool::Pool<Vec<jstream::KVS>>>,         // pool of []jstream.KVS used for output
    close: Option<Sender<()>>,                              // used for shutting down the splitter before end of stream
    reader_wg: Option<std::thread::JoinHandle<()>>,          // used to keep track of async reader.
}

// jstream::KVS needs Default for bpool::Pool<Vec<KVS>> only through Vec; nothing extra required.

/// queueItem is an item in the queue.
pub(crate) struct QueueItem {
    input: PMutex<Option<Vec<u8>>>,                                // raw input sent to the worker
    dst: (Sender<Vec<jstream::KVS>>, Receiver<Vec<jstream::KVS>>), // result of block decode
    err: PMutex<Option<Error>>,                                    // any error encountered will be set here
}

impl PReader {
    /// Read - reads single record.
    /// Once Read is called the previous record should no longer be referenced.
    pub fn read_into(&mut self, destination: Option<Box<dyn sql::Record>>) -> Result<Box<dyn sql::Record>> {
        let reader = self;
        reader.advance_to_unread_record()?;
        let kv_record = std::mem::take(&mut reader.current[reader.records_read]);
        reader.records_read += 1;

        let mut dst_rec = reuse_record(destination);
        dst_rec.kvs = kv_record;
        dst_rec.select_format = sql::SELECT_FMT_JSON;
        Ok(dst_rec)
    }

    // moves on to the next decoded block until an unread record is available;
    // records left in the current block are returned before any error.
    fn advance_to_unread_record(&mut self) -> Result<()> {
        let reader = self;
        while reader.current.len() <= reader.records_read {
            if let Some(error) = &reader.err {
                return Err(error.error());
            }
            // Move to next block
            let Ok(item) = reader.queue.as_ref().unwrap().recv() else {
                reader.err = Some(s3lite_errkit::Shared::new(io_eof()));
                return Err(io_eof());
            };
            reader.kv_dst_pool.put(std::mem::take(&mut reader.current));
            reader.current = item.dst.1.recv().unwrap_or_default();
            reader.err = item.err.lock().take().map(s3lite_errkit::Shared::new);
            reader.records_read = 0;
        }
        Ok(())
    }

    /// Close - closes underlying reader.
    pub fn close(&mut self) -> Result<()> {
        let reader = self;
        if reader.close.is_some() {
            drop(reader.close.take()); // close(r.close)
            if let Some(handle) = reader.reader_wg.take() {
                let _ = handle.join(); // r.readerWg.Wait()
            }
            reader.close = None;
        }
        reader.records_read = reader.current.len();
        if reader.err.is_none() {
            reader.err = Some(s3lite_errkit::Shared::new(io_eof()));
        }
        reader.read_closer.lock().close()
    }

    /// startReaders will read the header if needed and spin up a parser
    /// and a number of workers based on GOMAXPROCS.
    /// If an error is returned no goroutines have been started and r.err will have been set.
    pub(crate) fn start_readers(&mut self) {
        let reader = self;
        Arc::get_mut(&mut reader.buffer_pool).unwrap().new = Some(Box::new(|| vec![0u8; JSON_SPLIT_SIZE + 1024]));

        // Create queue
        let gomaxprocs = std::thread::available_parallelism().map(std::num::NonZero::get).unwrap_or(1);
        let (queue_tx, queue_rx) = bounded::<Arc<QueueItem>>(gomaxprocs);
        let (input_tx, input_rx) = bounded::<Arc<QueueItem>>(gomaxprocs);
        reader.queue = Some(queue_rx);
        reader.input = Some(input_rx.clone());
        let (close_tx, close_rx) = bounded::<()>(0);
        reader.close = Some(close_tx);

        // Start splitter
        let splitter = Splitter { buf: reader.buf.clone(), buffer_pool: reader.buffer_pool.clone(), close_rx, queue_tx, input_tx };
        reader.reader_wg = Some(std::thread::spawn(move || splitter.run()));

        // Start parsers
        for _ in 0..gomaxprocs {
            let parser = BlockParser {
                input_rx: input_rx.clone(),
                buffer_pool: reader.buffer_pool.clone(),
                kv_dst_pool: reader.kv_dst_pool.clone(),
            };
            std::thread::spawn(move || parser.run());
        }
    }
}

/// The splitter thread: cuts the input into blocks and hands them to the queue and to the parsers.
struct Splitter {
    buf: Arc<PMutex<BufioReader>>,
    buffer_pool: Arc<bpool::Pool<Vec<u8>>>,
    close_rx: Receiver<()>,
    queue_tx: Sender<Arc<QueueItem>>,
    input_tx: Sender<Arc<QueueItem>>,
}

impl Splitter {
    // defer close(r.input); close(r.queue); readerWg.Done() - senders drop on return
    fn run(self) {
        loop {
            let (next, error) = next_split(&self.buf, JSON_SPLIT_SIZE, self.buffer_pool.get_value());
            let has_err = error.is_some();
            let item = Arc::new(QueueItem { input: PMutex::new(Some(next)), dst: bounded(1), err: PMutex::new(error) });
            if !self.publish(item) || has_err {
                // Closed, or exit on any error.
                return;
            }
        }
    }

    // sends the block to the ordered queue and to the workers; false when the reader was closed meanwhile
    fn publish(&self, item: Arc<QueueItem>) -> bool {
        select! {
            recv(self.close_rx) -> _ => { return false; }
            send(self.queue_tx, item.clone()) -> _ => {}
        }
        select! {
            recv(self.close_rx) -> _ => { return false; }
            send(self.input_tx, item) -> _ => {}
        }
        true
    }
}

/// A parser worker: turns blocks of raw input into decoded records.
struct BlockParser {
    input_rx: Receiver<Arc<QueueItem>>,
    buffer_pool: Arc<bpool::Pool<Vec<u8>>>,
    kv_dst_pool: Arc<bpool::Pool<Vec<jstream::KVS>>>,
}

impl BlockParser {
    fn run(self) {
        while let Ok(in_) = self.input_rx.recv() {
            let input = in_.input.lock().take();
            let input = match input {
                Some(block) if !block.is_empty() => block,
                other => {
                    self.skip_empty_block(&in_, other);
                    continue;
                }
            };
            let (all, error) = self.parse_block(input);
            // We don't need the input any more.
            *in_.input.lock() = None;
            if let Some(error) = error {
                *in_.err.lock() = Some(error);
            }
            let _ = in_.dst.0.send(all);
        }
    }

    // An empty block: return the empty pooled buffer and answer with no records.
    fn skip_empty_block(&self, in_: &QueueItem, input: Option<Vec<u8>>) {
        if let Some(mut block) = input {
            block.clear();
            self.buffer_pool.put(block);
        }
        let _ = in_.dst.0.send(Vec::new());
    }

    // decodes all JSON values of one block
    fn parse_block(&self, input: Vec<u8>) -> (Vec<jstream::KVS>, Option<Error>) {
        let mut destination = self.kv_dst_pool.get_value();
        if destination.len() < 1000 {
            destination = Vec::with_capacity(1000);
        }

        // TODO(port): bytes.NewBuffer(in.input) shares the buffer with the pool; here the
        // buffer is moved into the decoder and not returned to bufferPool.
        let mut decoder = jstream::new_decoder(Box::new(std::io::Cursor::new(input)), 0).settle_fills().object_as_kvs().max_depth(100);
        let stream = decoder.stream();
        let mut all: Vec<jstream::KVS> = Vec::with_capacity(destination.capacity());
        all.extend(stream.iter().map(|mv| kvs_of_value(&mv)));
        let err = decoder.err().map(|err| Error::new(err_json_parsing_error(err)));
        (all, err)
    }
}

// the record of one decoded JSON value
fn kvs_of_value(mv: &jstream::MetaValue) -> jstream::KVS {
    if mv.value_type == jstream::OBJECT {
        // This is a JSON object type (that preserves key
        // order)
        return jstream::kvs_from_value(&mv.value);
    }
    // To be AWS S3 compatible Select for JSON needs to
    // output non-object JSON as single column value
    // i.e. a map with `_1` as key and value as the
    // non-object.
    jstream::KVS(vec![jstream::KV { key: "_1".to_string(), value: mv.value.clone() }])
}

/// nextSplit (free function form of PReader.nextSplit so that the splitter thread can call it).
pub(crate) fn next_split(rbuf: &PMutex<BufioReader>, skip: usize, destination: Vec<u8>) -> (Vec<u8>, Option<Error>) {
    let mut destination = destination;
    let mut buffer = rbuf.lock();
    if destination.capacity() < skip {
        destination = Vec::with_capacity(skip + 1024);
    }
    destination.resize(skip, 0);
    if skip > 0
        && let Some(err) = read_skipped(&mut buffer, &mut destination)
    {
        return (destination, Some(err));
    }

    let mut tail_len = destination.len();
    if let Some(i) = destination.iter().rposition(|&byte| byte == b'\n') {
        tail_len = destination.len() - i - 1;
    }
    let tail_start = destination.len() - tail_len;
    if tail_len > MAX_CHARS_PER_RECORD {
        return record_too_long(destination, tail_start);
    }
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

/// jsonSplitSize is the size of each block.
/// Blocks will read this much and find the first following newline.
/// 128KB appears to be a very reasonable default.
pub(crate) const JSON_SPLIT_SIZE: usize = 128 << 10;

/// S3 Select allows up to 1 MiB per input record.
pub(crate) const MAX_CHARS_PER_RECORD: usize = 1 << 20;

/// NewPReader - creates new parallel JSON reader using readCloser.
/// Should only be used for LINES types.
pub(crate) fn new_p_reader(read_closer: Box<dyn IoReadCloser + Send>, _args: &ReaderArgs) -> PReader {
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
