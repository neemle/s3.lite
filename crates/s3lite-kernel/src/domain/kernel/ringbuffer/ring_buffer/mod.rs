//! A bounded in-memory byte pipe between a writing and a reading thread (Go: `internal/ringbuffer` in blocking mode).
//!
//! The writer blocks while the buffer is full, the reader blocks while it is empty. Closing the buffer ends the
//! stream: with `EOF` the reader still drains what is buffered, with any other error it fails at once and the data
//! is dropped. A writer fails as soon as the buffer is closed, also while it waits for space.
#![warn(unused_must_use)]
use crate::internal::ioutil::{IoCloser, IoWriter};
use crate::prelude::Result;
use std::sync::Arc;
use parking_lot::{Condvar, Mutex};
use std::collections::VecDeque;

#[cfg(test)]
mod tests;

/// Why a read or a write ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RbErr {
    /// A write after the end of the stream was announced.
    WriteOnClosed,
    /// The end of the stream (io.EOF).
    EOF,
    /// Any other error (errors.New(..), ctx.Err(), ...).
    Other(String),
}

impl std::fmt::Display for RbErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RbErr::WriteOnClosed => f.write_str("write on closed ringbuffer"),
            RbErr::EOF => f.write_str("EOF"),
            RbErr::Other(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for RbErr {}

#[derive(Default)]
struct State {
    bytes: VecDeque<u8>,
    closed: Option<RbErr>,
}

impl State {
    /// What ends a read right now: a real error at once, the end of the stream once everything buffered was read.
    fn read_err(&self) -> Option<RbErr> {
        match &self.closed {
            Some(RbErr::EOF) if self.bytes.is_empty() => Some(RbErr::EOF),
            Some(RbErr::EOF) | None => None,
            Some(error) => Some(error.clone()),
        }
    }

    /// Moves up to `buffer.len()` buffered bytes into `buffer`; returns how many.
    fn take(&mut self, buffer: &mut [u8]) -> usize {
        let count = self.bytes.len().min(buffer.len());
        for (slot, byte) in buffer.iter_mut().zip(self.bytes.drain(..count)) {
            *slot = byte;
        }
        count
    }

    /// What a write fails with once the buffer is closed.
    fn write_err(&self) -> Option<RbErr> {
        self.closed.as_ref().map(|error| if *error == RbErr::EOF { RbErr::WriteOnClosed } else { error.clone() })
    }
}

/// The pipe: `capacity` bytes buffered between `write_from` and `read_into`.
pub struct RingBuffer {
    state: Mutex<State>,
    capacity: usize,
    data_ready: Condvar,  // signaled when bytes were written or the buffer was closed
    space_ready: Condvar, // signaled when bytes were read or the buffer was closed
}

/// A ring buffer that holds up to `capacity` bytes.
pub fn new_buffer(capacity: usize) -> Arc<RingBuffer> {
    Arc::new(RingBuffer { state: Mutex::new(State::default()), capacity, data_ready: Condvar::new(), space_ready: Condvar::new() })
}

impl RingBuffer {
    /// Reads up to `buffer.len()` bytes, waiting while nothing is buffered. Returns the bytes read, or the error that
    /// ended the stream (`EOF` after the last byte).
    pub fn read_into(&self, buffer: &mut [u8]) -> (usize, Option<RbErr>) {
        let mut state = self.state.lock();
        loop {
            if let Some(error) = state.read_err() {
                return (0, Some(error));
            }
            if buffer.is_empty() {
                return (0, None);
            }
            let count = state.take(buffer);
            if count > 0 {
                self.space_ready.notify_all();
                return (count, None);
            }
            self.data_ready.wait(&mut state);
        }
    }

    /// Writes all of `buffer`, waiting while the buffer is full. Returns the bytes written and, when the buffer was
    /// closed before all of them fit, the error that closed it.
    pub fn write_from(&self, buffer: &[u8]) -> (usize, Option<RbErr>) {
        let mut state = self.state.lock();
        let mut written = 0;
        while written < buffer.len() {
            if let Some(error) = state.write_err() {
                return (written, Some(error));
            }
            let count = (self.capacity - state.bytes.len()).min(buffer.len() - written);
            if count == 0 {
                self.space_ready.wait(&mut state);
                continue;
            }
            state.bytes.extend(&buffer[written..written + count]);
            written += count;
            self.data_ready.notify_all();
        }
        (written, None)
    }

    /// Ends the stream with `error` (`EOF` for none). A real error is never replaced, `EOF` is.
    pub fn close_with_error(&self, error: Option<RbErr>) {
        let mut state = self.state.lock();
        if matches!(&state.closed, Some(previous) if *previous != RbErr::EOF) {
            return;
        }
        state.closed = Some(error.unwrap_or(RbErr::EOF));
        self.data_ready.notify_all();
        self.space_ready.notify_all();
    }

    /// A writer onto this buffer; closing it ends the stream and waits until everything was read.
    pub fn write_closer(self: &Arc<Self>) -> Box<dyn crate::internal::ioutil::IoWriteCloser + Send> {
        Box::new(WriteCloser { ring_buffer: self.clone() })
    }
}

struct WriteCloser {
    ring_buffer: Arc<RingBuffer>,
}

impl std::io::Write for WriteCloser {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        let (written, error) = self.ring_buffer.write_from(buffer);
        error.map_or(Ok(written), |error| Err(std::io::Error::other(error)))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl IoWriter for WriteCloser {}

impl IoCloser for WriteCloser {
    /// Announces the end of the stream, then waits until the reader took every byte; fails when the reader gave up.
    fn close(&mut self) -> Result<()> {
        self.ring_buffer.close_with_error(None);
        let mut state = self.ring_buffer.state.lock();
        loop {
            if let Some(error) = state.closed.clone().filter(|error| *error != RbErr::EOF) {
                return Err(error.into());
            }
            if state.bytes.is_empty() {
                return Ok(());
            }
            self.ring_buffer.space_ready.wait(&mut state);
        }
    }
}
