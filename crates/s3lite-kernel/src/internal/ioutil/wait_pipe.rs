//! PORT OF go-src/internal/ioutil/wait_pipe.go (63 lines)
#![warn(unused_must_use)]
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::io::{Read, Write};
use parking_lot::{Condvar, Mutex};

#[cfg(test)]
#[path = "wait_pipe_regression_tests.rs"]
mod regression_tests;

// ---- stand-ins for Go's io.Pipe and sync.WaitGroup ----

// blocking runs a thread-blocking wait. On the multi-thread runtime it goes through block_in_place, which hands
// the worker's queue (including the LIFO slot, where `tokio::spawn` puts the task this wait may depend on) to
// another thread; a plain Condvar wait would deadlock when the awaited task sits behind the blocked worker.
fn blocking<R>(f: impl FnOnce() -> R) -> R {
    s3lite_rt::blocking(f)
}

// sync_WaitGroup - stand-in for sync.WaitGroup
#[derive(Clone, Default)]
pub struct SyncWaitGroup {
    inner: Arc<(Mutex<i64>, Condvar)>,
}

impl SyncWaitGroup {
    pub fn add_entry(&self, delta: i64) {
        let (mutex, cv) = &*self.inner;
        let mut n = mutex.lock();
        *n += delta;
        if *n <= 0 {
            cv.notify_all();
        }
    }
    pub fn done(&self) {
        self.add_entry(-1);
    }
    pub fn wait(&self) {
        let (mutex, cv) = &*self.inner;
        let mut n = mutex.lock();
        while *n > 0 {
            blocking(|| cv.wait(&mut n));
        }
    }
}

// pipeState - shared state of a synchronous in-memory pipe
#[derive(Default)]
pub(crate) struct PipeState {
    data: Vec<u8>,
    has_data: bool,
    rerr: Option<String>,   // reader closed with this error (None = still open)
    werr: Option<Option<String>>, // writer closed: Some(None) == io.EOF, Some(Some(e)) == custom error
}

type PipeShared = Arc<(Mutex<PipeState>, Condvar)>;

// io_PipeReader - stand-in for *io.PipeReader
pub struct IoPipeReader {
    pipe: PipeShared,
}

// io_PipeWriter - stand-in for *io.PipeWriter
pub struct IoPipeWriter {
    pipe: PipeShared,
}

// io_Pipe - stand-in for io.Pipe (synchronous, unbuffered)
pub fn io_pipe() -> (IoPipeReader, IoPipeWriter) {
    let pipe: PipeShared = Arc::new((Mutex::new(PipeState::default()), Condvar::new()));
    (IoPipeReader { pipe: pipe.clone() }, IoPipeWriter { pipe: pipe })
}

impl PipeState {
    // take_data - moves up to buf.len() pending bytes into buf and clears has_data once drained.
    fn take_data(&mut self, buffer: &mut [u8]) -> usize {
        let n = std::cmp::min(buffer.len(), self.data.len());
        buffer[..n].copy_from_slice(&self.data[..n]);
        self.data.drain(..n);
        if self.data.is_empty() {
            self.has_data = false;
        }
        n
    }
}

// writerEndResult - what a reader sees once the writer side is closed: EOF or the writer's error.
fn writer_end_result(werr: &Option<String>) -> std::io::Result<usize> {
    match werr {
        None => Ok(0), // io.EOF
        Some(error) => Err(std::io::Error::other(error.clone())),
    }
}

impl IoPipeReader {
    pub fn read_into(&self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let (mutex, cv) = &*self.pipe;
        let mut state = mutex.lock();
        loop {
            if let Some(error) = &state.rerr {
                return Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, error.clone()));
            }
            if state.has_data {
                let n = state.take_data(buffer);
                cv.notify_all();
                return Ok(n);
            }
            if let Some(w) = &state.werr {
                return writer_end_result(w);
            }
            blocking(|| cv.wait(&mut state));
        }
    }

    pub fn close_with_error(&self, err: Option<Error>) -> Result<()> {
        let (mutex, cv) = &*self.pipe;
        let mut state = mutex.lock();
        if state.rerr.is_none() {
            state.rerr = Some(match err {
                Some(error) => error.to_string(),
                None => "io: read/write on closed pipe".to_string(), // io.ErrClosedPipe
            });
        }
        cv.notify_all();
        Ok(())
    }

    pub fn close(&self) -> Result<()> {
        self.close_with_error(None)
    }
}

impl Read for IoPipeReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        IoPipeReader::read_into(self, buffer)
    }
}

impl IoPipeWriter {
    pub fn write_from(&self, bytes: &[u8]) -> std::io::Result<usize> {
        let (mutex, cv) = &*self.pipe;
        let mut state = mutex.lock();
        // Wait for the queued bytes to drain, or for either endpoint to close.
        while state.has_data && state.werr.is_none() && state.rerr.is_none() {
            blocking(|| cv.wait(&mut state));
        }
        if state.werr.is_some() {
            return Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "io: read/write on closed pipe"));
        }
        if let Some(error) = &state.rerr {
            return Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, error.clone()));
        }
        if bytes.is_empty() {
            return Ok(0);
        }
        state.data = bytes.to_vec();
        state.has_data = true;
        cv.notify_all();
        let total = bytes.len();
        // block until the reader consumed everything
        while state.has_data {
            if let Some(error) = state.rerr.clone() {
                let _remaining = state.data.len();
                state.data.clear();
                state.has_data = false;
                return Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, error));
            }
            blocking(|| cv.wait(&mut state));
        }
        Ok(total)
    }

    pub fn close_with_error(&self, err: Option<Error>) -> Result<()> {
        let (mutex, cv) = &*self.pipe;
        let mut state = mutex.lock();
        if state.werr.is_none() {
            state.werr = Some(err.map(|error| error.to_string()));
        }
        cv.notify_all();
        Ok(())
    }

    pub fn close(&self) -> Result<()> {
        self.close_with_error(None)
    }
}

impl Write for IoPipeWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        IoPipeWriter::write_from(self, bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

// PipeWriter is similar to io.PipeWriter with wait group
pub struct PipeWriter {
    pub pipe_writer: IoPipeWriter,
    pub once: std::sync::Once,
    pub done: Box<dyn Fn() + Send + Sync>,
}

impl PipeWriter {
    // CloseWithError close with supplied error the writer end.
    pub fn close_with_error(&self, err: Option<Error>) -> Result<()> {
        let err = self.pipe_writer.close_with_error(err);
        self.once.call_once(|| {
            (self.done)();
        });
        err
    }
}

impl std::ops::Deref for PipeWriter {
    type Target = IoPipeWriter;
    fn deref(&self) -> &IoPipeWriter {
        &self.pipe_writer
    }
}

impl Write for PipeWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.pipe_writer.write_from(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

// PipeReader is similar to io.PipeReader with wait group
pub struct PipeReader {
    pub pipe_reader: IoPipeReader,
    pub wait: Box<dyn Fn() + Send + Sync>,
}

impl PipeReader {
    // CloseWithError close with supplied error the reader end
    pub fn close_with_error(&self, err: Option<Error>) -> Result<()> {
        let err = self.pipe_reader.close_with_error(err);
        (self.wait)();
        err
    }
}

impl std::ops::Deref for PipeReader {
    type Target = IoPipeReader;
    fn deref(&self) -> &IoPipeReader {
        &self.pipe_reader
    }
}

impl Read for PipeReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.pipe_reader.read_into(buffer)
    }
}

// WaitPipe implements wait-group backend io.Pipe to provide
// synchronization between read() end with write() end.
pub fn wait_pipe() -> (PipeReader, PipeWriter) {
    let (reader, w) = io_pipe();
    let wg = SyncWaitGroup::default();
    wg.add_entry(1);
    let wg_wait = wg.clone();
    let wg_done = wg;
    let pr = PipeReader { pipe_reader: reader, wait: Box::new(move || wg_wait.wait()) };
    let pw = PipeWriter { pipe_writer: w, once: std::sync::Once::new(), done: Box::new(move || wg_done.done()) };
    (pr, pw)
}
