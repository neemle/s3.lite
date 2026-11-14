//! PORT OF go-src/internal/ioutil/wait_pipe.go (63 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::io::{Read, Write};
use std::sync::{Condvar, Mutex as StdMutex};

// ---- stand-ins for Go's io.Pipe and sync.WaitGroup ----

// blocking runs a thread-blocking wait. On the multi-thread runtime it goes through block_in_place, which hands
// the worker's queue (including the LIFO slot, where `tokio::spawn` puts the task this wait may depend on) to
// another thread; a plain Condvar wait would deadlock when the awaited task sits behind the blocked worker.
fn blocking<R>(f: impl FnOnce() -> R) -> R {
    crate::vendor::util::blocking(f)
}

// sync_WaitGroup - stand-in for sync.WaitGroup
#[derive(Clone, Default)]
pub struct sync_WaitGroup {
    inner: Arc<(StdMutex<i64>, Condvar)>,
}

impl sync_WaitGroup {
    pub fn Add(&self, delta: i64) {
        let (m, cv) = &*self.inner;
        let mut n = m.lock().unwrap();
        *n += delta;
        if *n <= 0 {
            cv.notify_all();
        }
    }
    pub fn Done(&self) {
        self.Add(-1);
    }
    pub fn Wait(&self) {
        let (m, cv) = &*self.inner;
        let mut n = m.lock().unwrap();
        while *n > 0 {
            n = blocking(|| cv.wait(n).unwrap());
        }
    }
}

// pipeState - shared state of a synchronous in-memory pipe
#[derive(Default)]
pub struct pipeState {
    data: Vec<u8>,
    has_data: bool,
    rerr: Option<String>,   // reader closed with this error (None = still open)
    werr: Option<Option<String>>, // writer closed: Some(None) == io.EOF, Some(Some(e)) == custom error
}

type PipeShared = Arc<(StdMutex<pipeState>, Condvar)>;

// io_PipeReader - stand-in for *io.PipeReader
pub struct io_PipeReader {
    p: PipeShared,
}

// io_PipeWriter - stand-in for *io.PipeWriter
pub struct io_PipeWriter {
    p: PipeShared,
}

// io_Pipe - stand-in for io.Pipe (synchronous, unbuffered)
pub fn io_Pipe() -> (io_PipeReader, io_PipeWriter) {
    let p: PipeShared = Arc::new((StdMutex::new(pipeState::default()), Condvar::new()));
    (io_PipeReader { p: p.clone() }, io_PipeWriter { p })
}

impl io_PipeReader {
    pub fn Read(&self, buf: &mut [u8]) -> std::io::Result<usize> {
        let (m, cv) = &*self.p;
        let mut s = m.lock().unwrap();
        loop {
            if let Some(e) = &s.rerr {
                return Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, e.clone()));
            }
            if s.has_data {
                let n = std::cmp::min(buf.len(), s.data.len());
                buf[..n].copy_from_slice(&s.data[..n]);
                s.data.drain(..n);
                if s.data.is_empty() {
                    s.has_data = false;
                }
                cv.notify_all();
                return Ok(n);
            }
            if let Some(w) = &s.werr {
                return match w {
                    None => Ok(0), // io.EOF
                    Some(e) => Err(std::io::Error::new(std::io::ErrorKind::Other, e.clone())),
                };
            }
            s = blocking(|| cv.wait(s).unwrap());
        }
    }

    pub fn CloseWithError(&self, err: Option<Error>) -> Result<()> {
        let (m, cv) = &*self.p;
        let mut s = m.lock().unwrap();
        if s.rerr.is_none() {
            s.rerr = Some(match err {
                Some(e) => e.to_string(),
                None => "io: read/write on closed pipe".to_string(), // io.ErrClosedPipe
            });
        }
        cv.notify_all();
        Ok(())
    }

    pub fn Close(&self) -> Result<()> {
        self.CloseWithError(None)
    }
}

impl Read for io_PipeReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        io_PipeReader::Read(self, buf)
    }
}

impl io_PipeWriter {
    pub fn Write(&self, b: &[u8]) -> std::io::Result<usize> {
        let (m, cv) = &*self.p;
        let mut s = m.lock().unwrap();
        if s.werr.is_some() {
            return Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "io: read/write on closed pipe"));
        }
        // wait for any previous data to be consumed
        while s.has_data && s.rerr.is_none() && s.werr.is_none() {
            s = blocking(|| cv.wait(s).unwrap());
        }
        if let Some(e) = &s.rerr {
            return Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, e.clone()));
        }
        if b.is_empty() {
            return Ok(0);
        }
        s.data = b.to_vec();
        s.has_data = true;
        cv.notify_all();
        let total = b.len();
        // block until the reader consumed everything
        while s.has_data {
            if let Some(e) = s.rerr.clone() {
                let remaining = s.data.len();
                s.data.clear();
                s.has_data = false;
                return Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, e.clone()));
            }
            s = blocking(|| cv.wait(s).unwrap());
        }
        Ok(total)
    }

    pub fn CloseWithError(&self, err: Option<Error>) -> Result<()> {
        let (m, cv) = &*self.p;
        let mut s = m.lock().unwrap();
        if s.werr.is_none() {
            s.werr = Some(err.map(|e| e.to_string()));
        }
        cv.notify_all();
        Ok(())
    }

    pub fn Close(&self) -> Result<()> {
        self.CloseWithError(None)
    }
}

impl Write for io_PipeWriter {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        io_PipeWriter::Write(self, b)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

// PipeWriter is similar to io.PipeWriter with wait group
pub struct PipeWriter {
    pub PipeWriter: io_PipeWriter,
    pub once: std::sync::Once,
    pub done: Box<dyn Fn() + Send + Sync>,
}

impl PipeWriter {
    // CloseWithError close with supplied error the writer end.
    pub fn CloseWithError(&self, err: Option<Error>) -> Result<()> {
        let err = self.PipeWriter.CloseWithError(err);
        self.once.call_once(|| {
            (self.done)();
        });
        err
    }
}

impl std::ops::Deref for PipeWriter {
    type Target = io_PipeWriter;
    fn deref(&self) -> &io_PipeWriter {
        &self.PipeWriter
    }
}

impl Write for PipeWriter {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.PipeWriter.Write(b)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

// PipeReader is similar to io.PipeReader with wait group
pub struct PipeReader {
    pub PipeReader: io_PipeReader,
    pub wait: Box<dyn Fn() + Send + Sync>,
}

impl PipeReader {
    // CloseWithError close with supplied error the reader end
    pub fn CloseWithError(&self, err: Option<Error>) -> Result<()> {
        let err = self.PipeReader.CloseWithError(err);
        (self.wait)();
        err
    }
}

impl std::ops::Deref for PipeReader {
    type Target = io_PipeReader;
    fn deref(&self) -> &io_PipeReader {
        &self.PipeReader
    }
}

impl Read for PipeReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.PipeReader.Read(buf)
    }
}

// WaitPipe implements wait-group backend io.Pipe to provide
// synchronization between read() end with write() end.
pub fn WaitPipe() -> (PipeReader, PipeWriter) {
    let (r, w) = io_Pipe();
    let wg = sync_WaitGroup::default();
    wg.Add(1);
    let wg_wait = wg.clone();
    let wg_done = wg.clone();
    let pr = PipeReader { PipeReader: r, wait: Box::new(move || wg_wait.Wait()) };
    let pw = PipeWriter { PipeWriter: w, once: std::sync::Once::new(), done: Box::new(move || wg_done.Done()) };
    (pr, pw)
}

// Go-style io.Reader adapter for the pipe reader (kept here: the trait lives in the gostd crate, the type in this one).
crate::impl_io_Reader_std!(PipeReader);
