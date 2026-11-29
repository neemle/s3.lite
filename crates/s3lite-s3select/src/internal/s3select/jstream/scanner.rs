//! PORT OF go-src/internal/s3select/jstream/scanner.go (114 lines)
#![warn(unused_must_use)]
use crate::prelude::Error;
use std::sync::Arc;

use std::io::Read;
use std::sync::atomic::{AtomicI64, Ordering};

use crossbeam_channel::{bounded, Receiver, Sender};
use parking_lot::Mutex as PMutex;

pub const CHUNK: usize = 4095; // ~4k
pub(crate) const MAX_UINT: u64 = !0u64;
pub(crate) const MAX_INT: i64 = (MAX_UINT >> 1) as i64;
pub(crate) const NULL_BYTE: u8 = 0u8;

pub(crate) struct Scanner {
    pub pos: i64,   // position in reader
    pub ipos: i64,  // internal buffer position
    pub ifill: i64, // internal buffer fill
    pub end: Arc<AtomicI64>,
    pub buf: Vec<u8>,                // internal buffer (with a lookback size of 1), len chunk+1
    pub nbuf: Arc<PMutex<Vec<u8>>>,  // next internal buffer, len chunk
    pub fill_req: Sender<()>,
    pub fill_ready: Receiver<i64>,
    pub reader_err: Arc<PMutex<Option<std::sync::Arc<Error>>>>, // underlying reader error, if any
    // reads the fill goroutine has completed, and how many fills were requested (see settleFill)
    reads_done: Arc<AtomicI64>,
    fills_requested: i64,
    /// wait for the fill thread after each fill request (see settleFill); set for decoders over in-memory input
    pub settle: bool,
}

pub(crate) fn new_scanner(reader: Box<dyn Read + Send>) -> Scanner {
    let (fill_req_tx, fill_req_rx) = bounded::<()>(0);
    let (fill_ready_tx, fill_ready_rx) = bounded::<i64>(0);
    let worker = FillWorker::new(reader, fill_req_rx, fill_ready_tx);
    let sr = Scanner {
        pos: 0,
        ipos: 0,
        ifill: 0,
        end: worker.end.clone(),
        buf: vec![0u8; CHUNK + 1],
        nbuf: worker.nbuf.clone(),
        fill_req: fill_req_tx,
        fill_ready: fill_ready_rx,
        reader_err: worker.reader_err.clone(),
        reads_done: worker.reads_done.clone(),
        fills_requested: 1,
        settle: false,
    };

    std::thread::spawn(move || worker.run());

    let _ = sr.fill_req.send(()); // initial fill

    sr
}

// the fill goroutine: reads the underlying reader into `nbuf` whenever a fill is requested
struct FillWorker {
    reader: Box<dyn Read + Send>,
    nbuf: Arc<PMutex<Vec<u8>>>,
    reader_err: Arc<PMutex<Option<std::sync::Arc<Error>>>>,
    end: Arc<AtomicI64>,
    reads_done: Arc<AtomicI64>,
    fill_req_rx: Receiver<()>,
    fill_ready_tx: Sender<i64>,
}

impl FillWorker {
    fn new(reader: Box<dyn Read + Send>, fill_req_rx: Receiver<()>, fill_ready_tx: Sender<i64>) -> FillWorker {
        FillWorker {
            reader: reader,
            nbuf: Arc::new(PMutex::new(vec![0u8; CHUNK])),
            reader_err: Arc::new(PMutex::new(None)),
            end: Arc::new(AtomicI64::new(MAX_INT)),
            reads_done: Arc::new(AtomicI64::new(0)),
            fill_req_rx,
            fill_ready_tx,
        }
    }

    // defer: atomic.StoreInt64(&sr.end, rpos); close(sr.fillReady) -- fillReadyTx drops on return
    fn run(mut self) {
        let mut rpos: i64 = 0; // total bytes read into buffer
        // (the requests end with the scanner: nobody asks where the input ends then)
        let requests = self.fill_req_rx.clone();
        for () in requests.iter() {
            if !self.fill(&mut rpos) {
                return;
            }
        }
    }

    // serves one fill request; false when no further fills can follow (end of input, error or no reader of the data)
    fn fill(&mut self, rpos: &mut i64) -> bool {
        loop {
            // scan:
            let res = {
                let mut nb = self.nbuf.lock();
                self.reader.read(&mut nb[..])
            };
            match res {
                // reader is exhausted (io.EOF)
                Ok(0) => return self.stop(*rpos),
                Ok(n) => return self.block_ready(n, rpos),
                // no data and no error, retry fill
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    // unexpected reader error
                    *self.reader_err.lock() = Some(std::sync::Arc::new(Error::new(error)));
                    return self.stop(*rpos);
                }
            }
        }
    }

    // the read is over: record where the input ends; always false (stop serving fills)
    fn stop(&self, rpos: i64) -> bool {
        self.end.store(rpos, Ordering::SeqCst);
        self.reads_done.fetch_add(1, Ordering::SeqCst);
        false
    }

    // `n` bytes were read into `nbuf`: tell the scanner; false when nobody listens any more
    fn block_ready(&self, n: usize, rpos: &mut i64) -> bool {
        *rpos += n as i64;
        self.reads_done.fetch_add(1, Ordering::SeqCst);
        if self.fill_ready_tx.send(n as i64).is_err() {
            self.end.store(*rpos, Ordering::SeqCst);
            return false;
        }
        true
    }
}

impl Scanner {
    /// remaining returns the number of unread bytes
    /// if EOF for the underlying reader has not yet been found,
    /// maximum possible integer value will be returned
    pub(crate) fn remaining(&self) -> i64 {
        if self.end.load(Ordering::SeqCst) == MAX_INT {
            return MAX_INT;
        }
        self.end.load(Ordering::SeqCst) - self.pos
    }

    /// read byte at current position (without advancing)
    pub(crate) fn cur(&self) -> u8 {
        self.buf[self.ipos as usize]
    }

    /// read next byte
    pub fn next(&mut self) -> u8 {
        if self.pos >= self.end.load(Ordering::SeqCst) {
            return NULL_BYTE;
        }
        self.ipos += 1;

        if self.ipos > self.ifill {
            // internal buffer is exhausted
            self.ifill = self.fill_ready.recv().unwrap_or(0);

            self.buf[0] = self.buf[self.buf.len() - 1]; // copy current last item to guarantee lookback
            {
                let nbuf = self.nbuf.lock();
                self.buf[1..].copy_from_slice(&nbuf[..]); // copy contents of pre-filled next buffer
            }
            self.ipos = 1; // move to beginning of internal buffer

            self.request_next_fill();
        }

        self.pos += 1;
        self.buf[self.ipos as usize]
    }

    // request next fill to be prepared
    fn request_next_fill(&mut self) {
        if self.end.load(Ordering::SeqCst) != MAX_INT {
            return;
        }
        let _ = self.fill_req.send(());
        self.fills_requested += 1;
        if self.settle {
            self.settle_fill();
        }
    }

    /// settleFill gives the fill thread the moment Go's scheduler gives its fill goroutine: the unbuffered `fillReq` send blocks the
    /// decoder until the goroutine has taken the request and, on the same P, it runs on to the read and its EOF before the
    /// decoder continues. So whether the end of a short input is known when `remaining()` is asked next is not left to a
    /// thread race: wait until the requested read is done (an in-memory reader finishes at once; the bound only covers a descheduled fill thread).
    fn settle_fill(&self) {
        let t0 = std::time::Instant::now();
        while self.reads_done.load(Ordering::SeqCst) < self.fills_requested && t0.elapsed() < std::time::Duration::from_millis(100) {
            std::thread::yield_now();
        }
    }

    /// back undoes a previous call to next(), moving backward one byte in the internal buffer.
    /// as we only guarantee a lookback buffer size of one, any subsequent calls to back()
    /// before calling next() may panic
    pub(crate) fn back(&mut self) {
        self.ipos -= 1;
        self.pos -= 1;
    }
}

#[cfg(test)]
#[path = "scanner_tests.rs"]
mod tests;
