//! PORT OF go-src/internal/s3select/jstream/scanner.go (114 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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
    let end = Arc::new(AtomicI64::new(maxInt));
    let nbuf = Arc::new(PMutex::new(vec![0u8; chunk]));
    let readerErr: Arc<PMutex<Option<std::sync::Arc<Error>>>> = Arc::new(PMutex::new(None));
    let (fillReqTx, fillReqRx) = bounded::<()>(0);
    let (fillReadyTx, fillReadyRx) = bounded::<i64>(0);
    let readsDone = Arc::new(AtomicI64::new(0));
    let sr = scanner {
        pos: 0,
        ipos: 0,
        ifill: 0,
        end: end.clone(),
        buf: vec![0u8; chunk + 1],
        nbuf: nbuf.clone(),
        fillReq: fillReqTx,
        fillReady: fillReadyRx,
        readerErr: readerErr.clone(),
        readsDone: readsDone.clone(),
        fillsRequested: 1,
        settle: false,
    };

    std::thread::spawn(move || {
        let mut r = r;
        let mut rpos: i64 = 0; // total bytes read into buffer

        // defer: atomic.StoreInt64(&sr.end, rpos); close(sr.fillReady) -- fillReadyTx drops on return
        let fillReadyTx = fillReadyTx;

        while fillReqRx.recv().is_ok() {
            loop {
                // scan:
                let res = {
                    let mut nb = nbuf.lock();
                    r.read(&mut nb[..])
                };
                match res {
                    Ok(0) => {
                        // reader is exhausted (io.EOF)
                        end.store(rpos, Ordering::SeqCst);
                        readsDone.fetch_add(1, Ordering::SeqCst);
                        return;
                    }
                    Ok(n) => {
                        rpos += n as i64;
                        readsDone.fetch_add(1, Ordering::SeqCst);
                        if fillReadyTx.send(n as i64).is_err() {
                            end.store(rpos, Ordering::SeqCst);
                            return;
                        }
                        break;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {
                        // no data and no error, retry fill
                        continue;
                    }
                    Err(e) => {
                        // unexpected reader error
                        *readerErr.lock() = Some(std::sync::Arc::new(Error::new(e)));
                        end.store(rpos, Ordering::SeqCst);
                        readsDone.fetch_add(1, Ordering::SeqCst);
                        return;
                    }
                }
            }
        }
        end.store(rpos, Ordering::SeqCst);
    });

    let _ = sr.fillReq.send(()); // initial fill

    sr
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

            // request next fill to be prepared
            if self.end.load(Ordering::SeqCst) == maxInt {
                let _ = self.fillReq.send(());
                self.fillsRequested += 1;
                if self.settle {
                    self.settleFill();
                }
            }
        }

        self.pos += 1;
        self.buf[self.ipos as usize]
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
