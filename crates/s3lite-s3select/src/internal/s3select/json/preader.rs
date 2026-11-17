//! PORT OF go-src/internal/s3select/json/preader.go (266 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::io::Read;
use std::sync::Arc;

use crossbeam_channel::{bounded, select, Receiver, Sender};
use parking_lot::Mutex as PMutex;

use crate::internal::bpool;
use crate::internal::ioutil::IoReadCloser;
use crate::internal::s3select::csv::{bufio_Err, bufio_NewReaderSize, bufio_Reader, io_EOF, isEOF};
use crate::internal::s3select::jstream;
use crate::internal::s3select::sql;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// Shared handle to the raw input.
struct SharedRC(Arc<PMutex<Box<dyn IoReadCloser + Send>>>);

impl Read for SharedRC {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.lock().read(buf)
    }
}

/// PReader - JSON record reader for S3Select.
/// Operates concurrently on line-delimited JSON.
pub struct PReader {
    args: ReaderArgs,
    readCloser: Arc<PMutex<Box<dyn IoReadCloser + Send>>>, // raw input
    buf: Arc<PMutex<bufio_Reader>>,                         // input to the splitter
    current: Vec<jstream::KVS>,                             // current block of results to be returned
    recordsRead: usize,                                     // number of records read in current slice
    input: Option<Receiver<Arc<queueItem>>>,                // input for workers
    queue: Option<Receiver<Arc<queueItem>>>,                // output from workers in order
    err: Option<s3lite_errkit::Shared>,                     // global error state, only touched by Reader.Read
    bufferPool: Arc<bpool::Pool<Vec<u8>>>,                  // pool of []byte objects for input
    kvDstPool: Arc<bpool::Pool<Vec<jstream::KVS>>>,         // pool of []jstream.KVS used for output
    close: Option<Sender<()>>,                              // used for shutting down the splitter before end of stream
    readerWg: Option<std::thread::JoinHandle<()>>,          // used to keep track of async reader.
}

// jstream::KVS needs Default for bpool::Pool<Vec<KVS>> only through Vec; nothing extra required.

/// queueItem is an item in the queue.
pub struct queueItem {
    input: PMutex<Option<Vec<u8>>>,                                // raw input sent to the worker
    dst: (Sender<Vec<jstream::KVS>>, Receiver<Vec<jstream::KVS>>), // result of block decode
    err: PMutex<Option<Error>>,                                    // any error encountered will be set here
}

impl PReader {
    /// Read - reads single record.
    /// Once Read is called the previous record should no longer be referenced.
    pub fn Read(&mut self, dst: Option<Box<dyn sql::Record>>) -> Result<Box<dyn sql::Record>> {
        let r = self;
        r.advanceToUnreadRecord()?;
        let kvRecord = std::mem::take(&mut r.current[r.recordsRead]);
        r.recordsRead += 1;

        let mut dstRec = reuseRecord(dst);
        dstRec.KVS = kvRecord;
        dstRec.SelectFormat = sql::SelectFmtJSON;
        Ok(dstRec)
    }

    // moves on to the next decoded block until an unread record is available;
    // records left in the current block are returned before any error.
    fn advanceToUnreadRecord(&mut self) -> Result<()> {
        let r = self;
        while r.current.len() <= r.recordsRead {
            if let Some(e) = &r.err {
                return Err(e.error());
            }
            // Move to next block
            let Ok(item) = r.queue.as_ref().unwrap().recv() else {
                r.err = Some(s3lite_errkit::Shared::new(io_EOF()));
                return Err(io_EOF());
            };
            r.kvDstPool.Put(std::mem::take(&mut r.current));
            r.current = item.dst.1.recv().unwrap_or_default();
            r.err = item.err.lock().take().map(s3lite_errkit::Shared::new);
            r.recordsRead = 0;
        }
        Ok(())
    }

    /// Close - closes underlying reader.
    pub fn Close(&mut self) -> Result<()> {
        let r = self;
        if r.close.is_some() {
            drop(r.close.take()); // close(r.close)
            if let Some(h) = r.readerWg.take() {
                let _ = h.join(); // r.readerWg.Wait()
            }
            r.close = None;
        }
        r.recordsRead = r.current.len();
        if r.err.is_none() {
            r.err = Some(s3lite_errkit::Shared::new(io_EOF()));
        }
        r.readCloser.lock().Close()
    }

    /// nextSplit will attempt to skip a number of bytes and
    /// return the buffer until the next newline occurs.
    /// The last block will be sent along with an io.EOF.
    pub fn nextSplit(&self, skip: usize, dst: Vec<u8>) -> (Vec<u8>, Option<Error>) {
        nextSplit(&self.buf, skip, dst)
    }

    /// startReaders will read the header if needed and spin up a parser
    /// and a number of workers based on GOMAXPROCS.
    /// If an error is returned no goroutines have been started and r.err will have been set.
    pub fn startReaders(&mut self) {
        let r = self;
        Arc::get_mut(&mut r.bufferPool).unwrap().New = Some(Box::new(|| vec![0u8; jsonSplitSize + 1024]));

        // Create queue
        let gomaxprocs = std::thread::available_parallelism().map(std::num::NonZero::get).unwrap_or(1);
        let (queueTx, queueRx) = bounded::<Arc<queueItem>>(gomaxprocs);
        let (inputTx, inputRx) = bounded::<Arc<queueItem>>(gomaxprocs);
        r.queue = Some(queueRx);
        r.input = Some(inputRx.clone());
        let (closeTx, closeRx) = bounded::<()>(0);
        r.close = Some(closeTx);

        // Start splitter
        let splitter = Splitter { buf: r.buf.clone(), bufferPool: r.bufferPool.clone(), closeRx, queueTx, inputTx };
        r.readerWg = Some(std::thread::spawn(move || splitter.run()));

        // Start parsers
        for _ in 0..gomaxprocs {
            let parser = BlockParser {
                inputRx: inputRx.clone(),
                bufferPool: r.bufferPool.clone(),
                kvDstPool: r.kvDstPool.clone(),
            };
            std::thread::spawn(move || parser.run());
        }
    }
}

/// The splitter thread: cuts the input into blocks and hands them to the queue and to the parsers.
struct Splitter {
    buf: Arc<PMutex<bufio_Reader>>,
    bufferPool: Arc<bpool::Pool<Vec<u8>>>,
    closeRx: Receiver<()>,
    queueTx: Sender<Arc<queueItem>>,
    inputTx: Sender<Arc<queueItem>>,
}

impl Splitter {
    // defer close(r.input); close(r.queue); readerWg.Done() - senders drop on return
    fn run(self) {
        loop {
            let (next, err) = nextSplit(&self.buf, jsonSplitSize, self.bufferPool.Get());
            let hasErr = err.is_some();
            let q = Arc::new(queueItem { input: PMutex::new(Some(next)), dst: bounded(1), err: PMutex::new(err) });
            if !self.publish(q) || hasErr {
                // Closed, or exit on any error.
                return;
            }
        }
    }

    // sends the block to the ordered queue and to the workers; false when the reader was closed meanwhile
    fn publish(&self, q: Arc<queueItem>) -> bool {
        select! {
            recv(self.closeRx) -> _ => { return false; }
            send(self.queueTx, q.clone()) -> _ => {}
        }
        select! {
            recv(self.closeRx) -> _ => { return false; }
            send(self.inputTx, q) -> _ => {}
        }
        true
    }
}

/// A parser worker: turns blocks of raw input into decoded records.
struct BlockParser {
    inputRx: Receiver<Arc<queueItem>>,
    bufferPool: Arc<bpool::Pool<Vec<u8>>>,
    kvDstPool: Arc<bpool::Pool<Vec<jstream::KVS>>>,
}

impl BlockParser {
    fn run(self) {
        while let Ok(in_) = self.inputRx.recv() {
            let input = in_.input.lock().take();
            let input = match input {
                Some(v) if !v.is_empty() => v,
                other => {
                    self.skipEmptyBlock(&in_, other);
                    continue;
                }
            };
            let (all, err) = self.parseBlock(input);
            // We don't need the input any more.
            *in_.input.lock() = None;
            if let Some(err) = err {
                *in_.err.lock() = Some(err);
            }
            let _ = in_.dst.0.send(all);
        }
    }

    // An empty block: return the empty pooled buffer and answer with no records.
    fn skipEmptyBlock(&self, in_: &queueItem, input: Option<Vec<u8>>) {
        if let Some(mut v) = input {
            v.clear();
            self.bufferPool.Put(v);
        }
        let _ = in_.dst.0.send(Vec::new());
    }

    // decodes all JSON values of one block
    fn parseBlock(&self, input: Vec<u8>) -> (Vec<jstream::KVS>, Option<Error>) {
        let mut dst = self.kvDstPool.Get();
        if dst.len() < 1000 {
            dst = Vec::with_capacity(1000);
        }

        // TODO(port): bytes.NewBuffer(in.input) shares the buffer with the pool; here the
        // buffer is moved into the decoder and not returned to bufferPool.
        let mut d = jstream::NewDecoder(Box::new(std::io::Cursor::new(input)), 0).SettleFills().ObjectAsKVS().MaxDepth(100);
        let stream = d.Stream();
        let mut all: Vec<jstream::KVS> = Vec::with_capacity(dst.capacity());
        all.extend(stream.iter().map(|mv| kvsOfValue(&mv)));
        let err = d.Err().map(|err| Error::new(errJSONParsingError(err)));
        (all, err)
    }
}

// the record of one decoded JSON value
fn kvsOfValue(mv: &jstream::MetaValue) -> jstream::KVS {
    if mv.ValueType == jstream::Object {
        // This is a JSON object type (that preserves key
        // order)
        return jstream::KVSFromValue(&mv.Value);
    }
    // To be AWS S3 compatible Select for JSON needs to
    // output non-object JSON as single column value
    // i.e. a map with `_1` as key and value as the
    // non-object.
    jstream::KVS(vec![jstream::KV { Key: "_1".to_string(), Value: mv.Value.clone() }])
}

/// nextSplit (free function form of PReader.nextSplit so that the splitter thread can call it).
pub fn nextSplit(rbuf: &PMutex<bufio_Reader>, skip: usize, dst: Vec<u8>) -> (Vec<u8>, Option<Error>) {
    let mut dst = dst;
    let mut buf = rbuf.lock();
    if dst.capacity() < skip {
        dst = Vec::with_capacity(skip + 1024);
    }
    dst.resize(skip, 0);
    if skip > 0
        && let Some(err) = readSkipped(&mut buf, &mut dst)
    {
        return (dst, Some(err));
    }

    let mut tailLen = dst.len();
    if let Some(i) = dst.iter().rposition(|&b| b == b'\n') {
        tailLen = dst.len() - i - 1;
    }
    let tailStart = dst.len() - tailLen;
    if tailLen > maxCharsPerRecord {
        return recordTooLong(dst, tailStart);
    }
    readUntilNewline(&mut buf, dst, tailLen)
}

// fills `dst` (already sized to the number of bytes to skip) from the input; an EOF after some
// but not all bytes is reported as io.EOF.
fn readSkipped(buf: &mut bufio_Reader, dst: &mut Vec<u8>) -> Option<Error> {
    // io.ReadFull(r.buf, dst)
    let (n, err) = crate::internal::ioutil::io_ReadFull(buf, &mut dst[..]);
    dst.truncate(n);
    let err = err?;
    // If an EOF happens after reading some but not all the bytes,
    // ReadFull returns ErrUnexpectedEOF; io.EOF and io.ErrUnexpectedEOF are both
    // reported as io.EOF here (see io_ReadFull) and handled identically below.
    if err.kind() == std::io::ErrorKind::UnexpectedEof {
        return Some(io_EOF());
    }
    Some(Error::new(err))
}

// the last record exceeds the S3 Select record-size limit: drop its partial bytes
fn recordTooLong(mut dst: Vec<u8>, tailStart: usize) -> (Vec<u8>, Option<Error>) {
    dst.truncate(tailStart);
    (dst, Some(Error::new(errOverMaxRecordSize(errLineTooLong()))))
}

// Reads until the next line while keeping the last record within the record-size limit.
fn readUntilNewline(buf: &mut bufio_Reader, mut dst: Vec<u8>, mut tailLen: usize) -> (Vec<u8>, Option<Error>) {
    let tailStart = dst.len() - tailLen;
    loop {
        let (in_, err) = buf.ReadSlice(b'\n');
        // the delimiter itself does not count when the line is complete
        let lineLen = if err.is_none() { in_.len() - 1 } else { in_.len() };
        if tailLen + lineLen > maxCharsPerRecord {
            return recordTooLong(dst, tailStart);
        }
        dst.extend_from_slice(&in_);
        match err {
            None => return (dst, None),
            Some(bufio_Err::ErrBufferFull) => tailLen += in_.len(),
            Some(bufio_Err::Other(err)) => return (dst, Some(err)),
        }
    }
}

/// jsonSplitSize is the size of each block.
/// Blocks will read this much and find the first following newline.
/// 128KB appears to be a very reasonable default.
pub const jsonSplitSize: usize = 128 << 10;

/// S3 Select allows up to 1 MiB per input record.
pub const maxCharsPerRecord: usize = 1 << 20;

/// NewPReader - creates new parallel JSON reader using readCloser.
/// Should only be used for LINES types.
pub fn NewPReader(readCloser: Box<dyn IoReadCloser + Send>, args: &ReaderArgs) -> PReader {
    let readCloser: Arc<PMutex<Box<dyn IoReadCloser + Send>>> = Arc::new(PMutex::new(readCloser));
    let mut r = PReader {
        args: args.clone(),
        buf: Arc::new(PMutex::new(bufio_NewReaderSize(Box::new(SharedRC(readCloser.clone())), jsonSplitSize * 2))),
        readCloser: readCloser,
        current: Vec::new(),
        recordsRead: 0,
        input: None,
        queue: None,
        err: None,
        bufferPool: Arc::new(bpool::Pool::default()),
        kvDstPool: Arc::new(bpool::Pool::default()),
        close: None, // make(chan struct{}) - created by startReaders
        readerWg: None,
    };
    r.startReaders();
    r
}
