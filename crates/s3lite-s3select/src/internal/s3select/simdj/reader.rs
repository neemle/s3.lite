//! PORT OF go-src/internal/s3select/simdj/reader.go (210 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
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
    pub err: Option<Arc<Mutex<Option<s3lite_errkit::Shared>>>>,
    pub readCloser: Option<Arc<dyn s3lite_rt::io::ReadCloser>>,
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
        let Ok(v) = self.decoded.recv() else {
            if let Some(e) = &self.err
                && let Some(err) = e.lock().unwrap().as_ref() {
                    return Err(errJSONParsingError(err.error()).into());
                }
            return Err(anyhow::Error::new(s3lite_errkit::StreamEnd));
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
        err: Arc<Mutex<Option<s3lite_errkit::Shared>>>,
        onReaderExit: Box<dyn FnOnce() + Send>,
    ) {
        let _guard = scopeguard_call(onReaderExit);
        StreamWorker { exitReader, decoded, err, tmpObj: simdjson::Object::default() }.run(input);
    }
}

// the reader thread: turns the streams of parsed JSON into the objects of `decoded`
struct StreamWorker {
    exitReader: Receiver<()>,
    decoded: Sender<simdjson::Object>,
    err: Arc<Mutex<Option<s3lite_errkit::Shared>>>,
    tmpObj: simdjson::Object,
}

impl StreamWorker {
    fn run(mut self, input: Receiver<simdjson::Stream>) {
        loop {
            let Some(mut inn) = self.nextStream(&input) else { return };
            let streamErr = inn.Error.take();
            let ended = streamErr.as_ref().is_some_and(|e| s3lite_errkit::is_stream_end(e));
            if let Some(e) = streamErr
                && !ended
            {
                *self.err.lock().unwrap() = Some(s3lite_errkit::Shared::new(e));
                return;
            }
            if let Some(value) = inn.Value.as_ref()
                && !self.readObjects(value)
            {
                return;
            }
            if ended {
                return;
            }
        }
    }

    // the next stream of parsed JSON; None when the reader was asked to exit
    fn nextStream(&self, input: &Receiver<simdjson::Stream>) -> Option<simdjson::Stream> {
        select! {
            recv(input) -> v => Some(v.unwrap_or_default()),
            recv(self.exitReader) -> _ => None,
        }
    }

    // sends the root objects of a block of parsed JSON; false when the reader has to stop (error or exit)
    fn readObjects(&mut self, value: &simdjson::ParsedJson) -> bool {
        let mut i = value.Iter();
        loop {
            let mut next = simdjson::Iter::default();
            let typ = match i.AdvanceIter(&mut next) {
                Ok(t) => t,
                Err(e) => return self.fail(e),
            };
            if typ == simdjson::Type::None {
                return true;
            }
            if typ != simdjson::Type::Root {
                return self.fail(anyhow!("unexpected root json type:{}", typ.String()));
            }
            if !self.sendRoot(&mut next) {
                return false;
            }
        }
    }

    // sends the object of one root; false when the reader has to stop (error or exit)
    fn sendRoot(&mut self, next: &mut simdjson::Iter) -> bool {
        let (typ, obj) = match next.Root(None) {
            Ok(v) => v,
            Err(e) => return self.fail(e),
        };
        if typ != simdjson::Type::Object {
            if typ == simdjson::Type::None {
                return true;
            }
            return self.fail(anyhow!("unexpected json type below root :{}", typ.String()));
        }

        let o = match obj.unwrap().Object(Some(&mut self.tmpObj)) {
            Ok(o) => o,
            Err(e) => return self.fail(e),
        };
        select! {
            recv(self.exitReader) -> _ => false,
            send(self.decoded, o) -> _ => true,
        }
    }

    // records the error that stops the reader; always false
    fn fail(&self, e: impl Into<s3lite_errkit::Shared>) -> bool {
        *self.err.lock().unwrap() = Some(e.into());
        false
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
pub fn NewReader(readCloser: Arc<dyn s3lite_rt::io::ReadCloser>, args: Option<json::ReaderArgs>) -> Reader {
    let (decodedTx, decodedRx) = bounded::<simdjson::Object>(1000);
    let (inputTx, inputRx) = bounded::<simdjson::Stream>(2);
    let (exitTx, exitRx) = bounded::<()>(0);
    let err: Arc<Mutex<Option<s3lite_errkit::Shared>>> = Arc::new(Mutex::new(None));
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
    let onReaderExit = readerExitFn(readCloser.clone(), inputRx.clone(), decodedTx.clone());

    // We cannot reuse as we are sending parsed objects elsewhere.
    simdjson::ParseNDStream(readCloser.clone(), inputTx, None);
    // Both startReader and onReaderExit hold a Sender clone; the channel closes when both are gone.
    let handle = std::thread::spawn(move || {
        Reader::startReader(inputRx, exitRx, decodedTx, err, onReaderExit);
    });
    r.readerWg = Some(handle);
    r
}

// what the reader thread does when it ends: closes the decoded channel and the input and drains the streams still coming
fn readerExitFn(rc: Arc<dyn s3lite_rt::io::ReadCloser>, inputRx: Receiver<simdjson::Stream>, decodedTx: Sender<simdjson::Object>) -> Box<dyn FnOnce() + Send> {
    Box::new(move || {
        drop(decodedTx); // close(r.decoded)
        let _ = rc.Close(); // Go ignores the returned error
        for _ in inputRx.iter() {
            // Read until EOF trickles through.
            // Otherwise, we risk the decoder hanging.
        }
    })
}

// NewElementReader - creates new JSON reader using readCloser.
pub fn NewElementReader(ch: Receiver<simdjson::Object>, err: Option<Arc<Mutex<Option<s3lite_errkit::Shared>>>>, args: Option<json::ReaderArgs>) -> Reader {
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
    pub r: Arc<dyn s3lite_rt::io::ReadCloser>,
}

impl safeCloser {
    pub fn new(r: Arc<dyn s3lite_rt::io::ReadCloser>) -> safeCloser {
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

impl s3lite_rt::io::ReadCloser for safeCloser {
    fn Read(&self, p: &mut [u8]) -> Result<usize> {
        safeCloser::Read(self, p)
    }
    fn Close(&self) -> Result<()> {
        safeCloser::Close(self)
    }
}
