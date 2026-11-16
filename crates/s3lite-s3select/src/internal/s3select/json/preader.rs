//! PORT OF go-src/internal/s3select/json/preader.go (266 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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

/// cloneError - Go errors are shared values, anyhow errors are not Clone.
fn cloneError(err: &Error) -> Error {
    if isEOF(err) {
        return io_EOF();
    }
    if let Some(e) = s3lite_errkit::find::<_, s3Error>(&err) {
        return Error::new(e.clone());
    }
    if let Some(e) = s3lite_errkit::find::<_, std::io::Error>(&err) {
        return Error::new(std::io::Error::new(e.kind(), e.to_string()));
    }
    crate::internal::ioutil::OwnedError(&err)
}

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
    err: Option<Error>,                                     // global error state, only touched by Reader.Read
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
        // If we have have any records left, return these before any error.
        while r.current.len() <= r.recordsRead {
            if let Some(e) = &r.err {
                return Err(cloneError(e));
            }
            // Move to next block
            let item = match r.queue.as_ref().unwrap().recv() {
                Ok(item) => item,
                Err(_) => {
                    r.err = Some(io_EOF());
                    return Err(io_EOF());
                }
            };
            r.kvDstPool.Put(std::mem::take(&mut r.current));
            r.current = item.dst.1.recv().unwrap_or_default();
            r.err = item.err.lock().take();
            r.recordsRead = 0;
        }
        let kvRecord = std::mem::take(&mut r.current[r.recordsRead]);
        r.recordsRead += 1;

        let mut dstRec: Box<Record> = match dst {
            Some(dst) => match dst.into_any().downcast::<Record>() {
                Ok(dstRec) => dstRec,
                Err(_) => Box::new(Record::default()),
            },
            None => Box::new(Record::default()),
        };
        dstRec.KVS = kvRecord;
        dstRec.SelectFormat = sql::SelectFmtJSON;
        Ok(dstRec)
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
            r.err = Some(io_EOF());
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
        let gomaxprocs = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
        let (queueTx, queueRx) = bounded::<Arc<queueItem>>(gomaxprocs);
        let (inputTx, inputRx) = bounded::<Arc<queueItem>>(gomaxprocs);
        r.queue = Some(queueRx);
        r.input = Some(inputRx.clone());
        let (closeTx, closeRx) = bounded::<()>(0);
        r.close = Some(closeTx);

        // Start splitter
        {
            let buf = r.buf.clone();
            let bufferPool = r.bufferPool.clone();
            r.readerWg = Some(std::thread::spawn(move || {
                // defer close(r.input); close(r.queue); readerWg.Done() - senders drop on return
                let queueTx = queueTx;
                let inputTx = inputTx;
                loop {
                    let (next, err) = nextSplit(&buf, jsonSplitSize, bufferPool.Get());
                    let hasErr = err.is_some();
                    let q = Arc::new(queueItem {
                        input: PMutex::new(Some(next)),
                        dst: bounded(1),
                        err: PMutex::new(err),
                    });
                    select! {
                        recv(closeRx) -> _ => { return; }
                        send(queueTx, q.clone()) -> _ => {}
                    }

                    select! {
                        recv(closeRx) -> _ => { return; }
                        send(inputTx, q) -> _ => {}
                    }
                    if hasErr {
                        // Exit on any error.
                        return;
                    }
                }
            }));
        }

        // Start parsers
        for _ in 0..gomaxprocs {
            let inputRx = inputRx.clone();
            let bufferPool = r.bufferPool.clone();
            let kvDstPool = r.kvDstPool.clone();
            std::thread::spawn(move || {
                while let Ok(in_) = inputRx.recv() {
                    let input = in_.input.lock().take();
                    if input.as_ref().map(|v| v.len()).unwrap_or(0) == 0 {
                        if let Some(mut v) = input {
                            v.clear();
                            bufferPool.Put(v);
                        }
                        let _ = in_.dst.0.send(Vec::new());
                        continue;
                    }
                    let input = input.unwrap();
                    let mut dst = kvDstPool.Get();
                    if dst.len() < 1000 {
                        dst = Vec::with_capacity(1000);
                    }

                    // TODO(port): bytes.NewBuffer(in.input) shares the buffer with the pool; here the
                    // buffer is moved into the decoder and not returned to bufferPool.
                    let mut d = jstream::NewDecoder(Box::new(std::io::Cursor::new(input)), 0).SettleFills().ObjectAsKVS().MaxDepth(100);
                    let stream = d.Stream();
                    let mut all: Vec<jstream::KVS> = Vec::with_capacity(dst.capacity());
                    for mv in stream.iter() {
                        let kvs: jstream::KVS;
                        if mv.ValueType == jstream::Object {
                            // This is a JSON object type (that preserves key
                            // order)
                            kvs = jstream::KVSFromValue(&mv.Value);
                        } else {
                            // To be AWS S3 compatible Select for JSON needs to
                            // output non-object JSON as single column value
                            // i.e. a map with `_1` as key and value as the
                            // non-object.
                            kvs = jstream::KVS(vec![jstream::KV { Key: "_1".to_string(), Value: mv.Value.clone() }]);
                        }
                        all.push(kvs);
                    }
                    // We don't need the input any more.
                    *in_.input.lock() = None;
                    if let Some(err) = d.Err() {
                        *in_.err.lock() = Some(Error::new(errJSONParsingError(err)));
                    }
                    let _ = in_.dst.0.send(all);
                }
            });
        }
    }
}

/// nextSplit (free function form of PReader.nextSplit so that the splitter thread can call it).
pub fn nextSplit(rbuf: &PMutex<bufio_Reader>, skip: usize, dst: Vec<u8>) -> (Vec<u8>, Option<Error>) {
    let mut dst = dst;
    let mut buf = rbuf.lock();
    if dst.capacity() < skip {
        dst = Vec::with_capacity(skip + 1024);
    }
    dst.resize(skip, 0);
    if skip > 0 {
        // io.ReadFull(r.buf, dst)
        let (n, err) = crate::internal::ioutil::io_ReadFull(&mut *buf, &mut dst[..]);
        if let Some(err) = err {
            // If an EOF happens after reading some but not all the bytes,
            // ReadFull returns ErrUnexpectedEOF; io.EOF and io.ErrUnexpectedEOF are both
            // reported as io.EOF here (see io_ReadFull) and handled identically below.
            dst.truncate(n);
            if err.kind() == std::io::ErrorKind::UnexpectedEof {
                return (dst, Some(io_EOF()));
            }
            return (dst, Some(Error::new(err)));
        }
        dst.truncate(n);
    }

    let mut tailLen = dst.len();
    if let Some(i) = dst.iter().rposition(|&b| b == b'\n') {
        tailLen = dst.len() - i - 1;
    }
    let tailStart = dst.len() - tailLen;
    if tailLen > maxCharsPerRecord {
        dst.truncate(tailStart);
        return (dst, Some(Error::new(errOverMaxRecordSize(errLineTooLong()))));
    }

    loop {
        let (in_, err) = buf.ReadSlice(b'\n');
        match err {
            None => {
                if tailLen + in_.len() - 1 > maxCharsPerRecord {
                    dst.truncate(tailStart);
                    return (dst, Some(Error::new(errOverMaxRecordSize(errLineTooLong()))));
                }
                dst.extend_from_slice(&in_);
                return (dst, None);
            }
            Some(bufio_Err::ErrBufferFull) => {
                if tailLen + in_.len() > maxCharsPerRecord {
                    dst.truncate(tailStart);
                    return (dst, Some(Error::new(errOverMaxRecordSize(errLineTooLong()))));
                }
                dst.extend_from_slice(&in_);
                tailLen += in_.len();
            }
            Some(bufio_Err::Other(err)) => {
                if tailLen + in_.len() > maxCharsPerRecord {
                    dst.truncate(tailStart);
                    return (dst, Some(Error::new(errOverMaxRecordSize(errLineTooLong()))));
                }
                dst.extend_from_slice(&in_);
                return (dst, Some(err));
            }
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
