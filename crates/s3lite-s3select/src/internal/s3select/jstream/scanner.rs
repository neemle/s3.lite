//! PORT OF go-src/internal/s3select/jstream/scanner.go (114 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::io::Read;
use std::sync::atomic::{AtomicI64, Ordering};

use crossbeam_channel::{bounded, Receiver, Sender};
use parking_lot::Mutex as PMutex;

pub const chunk: usize = 4095; // ~4k
pub const maxUint: u64 = !0u64;
pub const maxInt: i64 = (maxUint >> 1) as i64;
pub const nullByte: u8 = 0u8;

pub struct scanner {
    pub pos: i64,   // position in reader
    pub ipos: i64,  // internal buffer position
    pub ifill: i64, // internal buffer fill
    pub end: Arc<AtomicI64>,
    pub buf: Vec<u8>,                // internal buffer (with a lookback size of 1), len chunk+1
    pub nbuf: Arc<PMutex<Vec<u8>>>,  // next internal buffer, len chunk
    pub fillReq: Sender<()>,
    pub fillReady: Receiver<i64>,
    pub readerErr: Arc<PMutex<Option<std::sync::Arc<Error>>>>, // underlying reader error, if any
    // reads the fill goroutine has completed, and how many fills were requested (see settleFill)
    readsDone: Arc<AtomicI64>,
    fillsRequested: i64,
    /// wait for the fill thread after each fill request (see settleFill); set for decoders over in-memory input
    pub settle: bool,
}

pub fn newScanner(r: Box<dyn Read + Send>) -> scanner {
    let (fillReqTx, fillReqRx) = bounded::<()>(0);
    let (fillReadyTx, fillReadyRx) = bounded::<i64>(0);
    let worker = FillWorker::new(r, fillReqRx, fillReadyTx);
    let sr = scanner {
        pos: 0,
        ipos: 0,
        ifill: 0,
        end: worker.end.clone(),
        buf: vec![0u8; chunk + 1],
        nbuf: worker.nbuf.clone(),
        fillReq: fillReqTx,
        fillReady: fillReadyRx,
        readerErr: worker.readerErr.clone(),
        readsDone: worker.readsDone.clone(),
        fillsRequested: 1,
        settle: false,
    };

    std::thread::spawn(move || worker.run());

    let _ = sr.fillReq.send(()); // initial fill

    sr
}

// the fill goroutine: reads the underlying reader into `nbuf` whenever a fill is requested
struct FillWorker {
    r: Box<dyn Read + Send>,
    nbuf: Arc<PMutex<Vec<u8>>>,
    readerErr: Arc<PMutex<Option<std::sync::Arc<Error>>>>,
    end: Arc<AtomicI64>,
    readsDone: Arc<AtomicI64>,
    fillReqRx: Receiver<()>,
    fillReadyTx: Sender<i64>,
}

impl FillWorker {
    fn new(r: Box<dyn Read + Send>, fillReqRx: Receiver<()>, fillReadyTx: Sender<i64>) -> FillWorker {
        FillWorker {
            r,
            nbuf: Arc::new(PMutex::new(vec![0u8; chunk])),
            readerErr: Arc::new(PMutex::new(None)),
            end: Arc::new(AtomicI64::new(maxInt)),
            readsDone: Arc::new(AtomicI64::new(0)),
            fillReqRx,
            fillReadyTx,
        }
    }

    // defer: atomic.StoreInt64(&sr.end, rpos); close(sr.fillReady) -- fillReadyTx drops on return
    fn run(mut self) {
        let mut rpos: i64 = 0; // total bytes read into buffer
        while self.fillReqRx.recv().is_ok() {
            if !self.fill(&mut rpos) {
                return;
            }
        }
        self.end.store(rpos, Ordering::SeqCst);
    }

    // serves one fill request; false when no further fills can follow (end of input, error or no reader of the data)
    fn fill(&mut self, rpos: &mut i64) -> bool {
        loop {
            // scan:
            let res = {
                let mut nb = self.nbuf.lock();
                self.r.read(&mut nb[..])
            };
            match res {
                // reader is exhausted (io.EOF)
                Ok(0) => return self.stop(*rpos),
                Ok(n) => return self.blockReady(n, rpos),
                // no data and no error, retry fill
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    // unexpected reader error
                    *self.readerErr.lock() = Some(std::sync::Arc::new(Error::new(e)));
                    return self.stop(*rpos);
                }
            }
        }
    }

    // the read is over: record where the input ends; always false (stop serving fills)
    fn stop(&self, rpos: i64) -> bool {
        self.end.store(rpos, Ordering::SeqCst);
        self.readsDone.fetch_add(1, Ordering::SeqCst);
        false
    }

    // `n` bytes were read into `nbuf`: tell the scanner; false when nobody listens any more
    fn blockReady(&self, n: usize, rpos: &mut i64) -> bool {
        *rpos += n as i64;
        self.readsDone.fetch_add(1, Ordering::SeqCst);
        if self.fillReadyTx.send(n as i64).is_err() {
            self.end.store(*rpos, Ordering::SeqCst);
            return false;
        }
        true
    }
}

impl scanner {
    /// remaining returns the number of unread bytes
    /// if EOF for the underlying reader has not yet been found,
    /// maximum possible integer value will be returned
    pub fn remaining(&self) -> i64 {
        if self.end.load(Ordering::SeqCst) == maxInt {
            return maxInt;
        }
        self.end.load(Ordering::SeqCst) - self.pos
    }

    /// read byte at current position (without advancing)
    pub fn cur(&self) -> u8 {
        self.buf[self.ipos as usize]
    }

    /// read next byte
    pub fn next(&mut self) -> u8 {
        if self.pos >= self.end.load(Ordering::SeqCst) {
            return nullByte;
        }
        self.ipos += 1;

        if self.ipos > self.ifill {
            // internal buffer is exhausted
            self.ifill = self.fillReady.recv().unwrap_or(0);

            self.buf[0] = self.buf[self.buf.len() - 1]; // copy current last item to guarantee lookback
            {
                let nbuf = self.nbuf.lock();
                self.buf[1..].copy_from_slice(&nbuf[..]); // copy contents of pre-filled next buffer
            }
            self.ipos = 1; // move to beginning of internal buffer

            self.requestNextFill();
        }

        self.pos += 1;
        self.buf[self.ipos as usize]
    }

    // request next fill to be prepared
    fn requestNextFill(&mut self) {
        if self.end.load(Ordering::SeqCst) != maxInt {
            return;
        }
        let _ = self.fillReq.send(());
        self.fillsRequested += 1;
        if self.settle {
            self.settleFill();
        }
    }

    /// settleFill gives the fill thread the moment Go's scheduler gives its fill goroutine: the unbuffered `fillReq` send blocks the
    /// decoder until the goroutine has taken the request and, on the same P, it runs on to the read and its EOF before the
    /// decoder continues. So whether the end of a short input is known when `remaining()` is asked next is not left to a
    /// thread race: wait until the requested read is done (an in-memory reader finishes at once; the bound only covers a descheduled fill thread).
    fn settleFill(&self) {
        let t0 = std::time::Instant::now();
        while self.readsDone.load(Ordering::SeqCst) < self.fillsRequested && t0.elapsed() < std::time::Duration::from_millis(100) {
            std::thread::yield_now();
        }
    }

    /// back undoes a previous call to next(), moving backward one byte in the internal buffer.
    /// as we only guarantee a lookback buffer size of one, any subsequent calls to back()
    /// before calling next() may panic
    pub fn back(&mut self) {
        if self.ipos <= 0 {
            panic!("back buffer exhausted");
        }
        self.ipos -= 1;
        self.pos -= 1;
    }
}
