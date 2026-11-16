//! PORT OF go-src/internal/s3select/simdj/reader.go (210 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::sync::atomic::{AtomicU32, Ordering};
use crossbeam_channel::{bounded, select, Receiver, Sender};

use crate::internal::s3select::json;
use crate::internal::s3select::sql;
use crate::vendor::simdjson;

// Reader - JSON record reader for S3Select.
// TODO(port): Go channels are crossbeam_channel here (select! + close-by-drop semantics),
// goroutines are std threads, sync.WaitGroup is a JoinHandle.
pub struct Reader {
    pub args: Option<json::ReaderArgs>,
    pub input: Option<Receiver<simdjson::Stream>>,
    pub decoded: Receiver<simdjson::Object>,

    // err will only be returned after decoded has been closed.
    pub err: Option<Arc<Mutex<Option<Error>>>>,
    pub readCloser: Option<Arc<dyn crate::vendor::io::ReadCloser>>,
    pub onReaderExit: Option<Box<dyn FnOnce() + Send>>,

    // dropping the Sender closes the channel (Go: close(r.exitReader))
    pub exitReader: Option<Sender<()>>,
    pub exitReaderRx: Option<Receiver<()>>,
    pub decodedTx: Option<Sender<simdjson::Object>>,
    pub readerWg: Option<std::thread::JoinHandle<()>>,
}

impl Reader {
    // Read - reads single record.
    pub fn Read(&mut self, dst: Option<Box<dyn sql::Record>>) -> Result<Box<dyn sql::Record>> {
        let v = match self.decoded.recv() {
            Ok(v) => v,
            Err(_) => {
                if let Some(e) = &self.err {
                    if let Some(err) = e.lock().unwrap().as_ref() {
                        return Err(errJSONParsingError(crate::internal::ioutil::OwnedError(&err)).into());
                    }
                }
                return Err(anyhow::Error::new(s3lite_errkit::StreamEnd));
            }
        };
        let mut dstRec = match dst.and_then(|d| d.into_any().downcast::<Record>().ok()) {
            Some(r) => r,
            None => Box::new(Record::default()),
        };
        dstRec.object = v;
        Ok(dstRec)
    }

    // Close - closes underlying reader.
    pub fn Close(&mut self) -> Result<()> {
        // Close the input.
        // Potentially racy if the stream decoder is still reading.
        if let Some(rc) = &self.readCloser {
            let _ = rc.Close(); // Go ignores the returned error
        }
        if self.exitReader.is_some() {
            // close(r.exitReader)
            self.exitReader = None;
            if let Some(wg) = self.readerWg.take() {
                let _ = wg.join();
            }
            self.exitReaderRx = None;
            self.input = None;
        }
        Ok(())
    }

    // startReader will start a reader that accepts input from r.input.
    // Input should be root -> object input. Each root indicates a record.
    // If r.input is closed, it is assumed that no more input will come.
    // When this function returns r.readerWg will be decremented and r.decoded will be closed.
    // On errors, r.err will be set. This should only be accessed after r.decoded has been closed.
    pub fn startReader(
        input: Receiver<simdjson::Stream>,
        exitReader: Receiver<()>,
        decoded: Sender<simdjson::Object>,
        err: Arc<Mutex<Option<Error>>>,
        onReaderExit: Box<dyn FnOnce() + Send>,
    ) {
        let _guard = scopeguard_call(onReaderExit);
        let mut tmpObj = simdjson::Object::default();
        loop {
            let inn: simdjson::Stream;
            select! {
                recv(input) -> v => {
                    match v {
                        Ok(v) => inn = v,
                        Err(_) => inn = simdjson::Stream::default(),
                    }
                },
                recv(exitReader) -> _ => {
                    return;
                },
            }
            if inn.Error.is_some() && !s3lite_errkit::is_stream_end(inn.Error.as_ref().unwrap()) {
                *err.lock().unwrap() = Some(crate::internal::ioutil::OwnedError(inn.Error.as_ref().unwrap()));
                return;
            }
            if inn.Value.is_none() {
                if inn.Error.is_some() && s3lite_errkit::is_stream_end(inn.Error.as_ref().unwrap()) {
                    return;
                }
                continue;
            }
            let mut i = inn.Value.as_ref().unwrap().Iter();
            'readloop: loop {
                let mut next = simdjson::Iter::default();
                let typ = match i.AdvanceIter(&mut next) {
                    Ok(t) => t,
                    Err(e) => {
                        *err.lock().unwrap() = Some(e);
                        return;
                    }
                };
                match typ {
                    simdjson::Type::None => break 'readloop,
                    simdjson::Type::Root => {
                        let (typ, obj) = match next.Root(None) {
                            Ok(v) => v,
                            Err(e) => {
                                *err.lock().unwrap() = Some(e);
                                return;
                            }
                        };
                        if typ != simdjson::Type::Object {
                            if typ == simdjson::Type::None {
                                continue;
                            }
                            *err.lock().unwrap() = Some(anyhow!("unexpected json type below root :{}", typ.String()));
                            return;
                        }

                        let o = match obj.unwrap().Object(Some(&mut tmpObj)) {
                            Ok(o) => o,
                            Err(e) => {
                                *err.lock().unwrap() = Some(e);
                                return;
                            }
                        };
                        select! {
                            recv(exitReader) -> _ => {
                                return;
                            },
                            send(decoded, o.clone()) -> _ => {},
                        }
                    }
                    _ => {
                        *err.lock().unwrap() = Some(anyhow!("unexpected root json type:{}", typ.String()));
                        return;
                    }
                }
            }
            if inn.Error.is_some() && s3lite_errkit::is_stream_end(inn.Error.as_ref().unwrap()) {
                return;
            }
        }
    }
}

// runs f when dropped (Go: defer r.onReaderExit())
struct scopeguard_call_t(Option<Box<dyn FnOnce() + Send>>);
impl Drop for scopeguard_call_t {
    fn drop(&mut self) {
        if let Some(f) = self.0.take() {
            f();
        }
    }
}
fn scopeguard_call(f: Box<dyn FnOnce() + Send>) -> scopeguard_call_t {
    scopeguard_call_t(Some(f))
}

// NewReader - creates new JSON reader using readCloser.
pub fn NewReader(readCloser: Arc<dyn crate::vendor::io::ReadCloser>, args: Option<json::ReaderArgs>) -> Reader {
    let (decodedTx, decodedRx) = bounded::<simdjson::Object>(1000);
    let (inputTx, inputRx) = bounded::<simdjson::Stream>(2);
    let (exitTx, exitRx) = bounded::<()>(0);
    let err: Arc<Mutex<Option<Error>>> = Arc::new(Mutex::new(None));
    let mut r = Reader {
        args,
        readCloser: Some(Arc::new(safeCloser::new(readCloser.clone()))),
        decoded: decodedRx,
        input: Some(inputRx.clone()),
        exitReader: Some(exitTx),
        exitReaderRx: Some(exitRx.clone()),
        decodedTx: None,
        err: Some(err.clone()),
        onReaderExit: None,
        readerWg: None,
    };
    let onReaderExit: Box<dyn FnOnce() + Send> = {
        let rc = readCloser.clone();
        let inputRx = inputRx.clone();
        let decodedTx = decodedTx.clone();
        Box::new(move || {
            drop(decodedTx); // close(r.decoded)
            let _ = rc.Close(); // Go ignores the returned error
            for _ in inputRx.iter() {
                // Read until EOF trickles through.
                // Otherwise, we risk the decoder hanging.
            }
        })
    };

    // We cannot reuse as we are sending parsed objects elsewhere.
    simdjson::ParseNDStream(readCloser.clone(), inputTx, None);
    // Both startReader and onReaderExit hold a Sender clone; the channel closes when both are gone.
    let handle = std::thread::spawn(move || {
        Reader::startReader(inputRx, exitRx, decodedTx, err, onReaderExit);
    });
    r.readerWg = Some(handle);
    r
}

// NewElementReader - creates new JSON reader using readCloser.
pub fn NewElementReader(ch: Receiver<simdjson::Object>, err: Option<Arc<Mutex<Option<Error>>>>, args: Option<json::ReaderArgs>) -> Reader {
    Reader {
        args,
        decoded: ch,
        err,
        readCloser: None,
        input: None,
        onReaderExit: None,
        exitReader: None,
        exitReaderRx: None,
        decodedTx: None,
        readerWg: None,
    }
}

// safeCloser will wrap a Reader as a ReadCloser.
// It is safe to call Close while the reader is being used.
pub struct safeCloser {
    pub closed: AtomicU32,
    pub r: Arc<dyn crate::vendor::io::ReadCloser>,
}

impl safeCloser {
    pub fn new(r: Arc<dyn crate::vendor::io::ReadCloser>) -> safeCloser {
        safeCloser { closed: AtomicU32::new(0), r }
    }

    // Read returns Ok(0) on io.EOF.
    pub fn Read(&self, p: &mut [u8]) -> Result<usize> {
        if self.closed.load(Ordering::SeqCst) == 1 {
            return Ok(0);
        }
        let n = self.r.Read(p)?;
        if self.closed.load(Ordering::SeqCst) == 1 {
            return Ok(0);
        }
        Ok(n)
    }

    pub fn Close(&self) -> Result<()> {
        let _ = self.closed.compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst);
        Ok(())
    }
}

impl crate::vendor::io::ReadCloser for safeCloser {
    fn Read(&self, p: &mut [u8]) -> Result<usize> {
        safeCloser::Read(self, p)
    }
    fn Close(&self) -> Result<()> {
        safeCloser::Close(self)
    }
}
