//! The tests of the crate. They live in one binary with the code (not in `tests/`) because they reach the private
//! pieces: the emitters of the block encoder, the index serialization and the stream decoder.
mod blocks;
mod contract;
mod encoder;
mod golden;
mod hostile_block;
mod index;
mod streams;

use std::io::{Cursor, Read};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// The one sink type of the writer tests (coverage counts a generic function per instantiation, so every writer test uses
/// this type): it records what is written and can be told to accept only some writes and then fail or take nothing.
#[derive(Clone, Default)]
pub(crate) struct Sink {
    pub(crate) data: Arc<Mutex<Vec<u8>>>,
    failure: Option<Failure>,
}

#[derive(Clone, Copy)]
struct Failure {
    writes_left: usize,
    silent: bool,
}

impl Sink {
    /// A sink that accepts `writes_left` writes, then reports an error (or, if `silent`, takes zero bytes).
    pub(crate) fn failing_after(writes_left: usize, silent: bool) -> Sink {
        Sink { data: Arc::default(), failure: Some(Failure { writes_left, silent }) }
    }

    pub(crate) fn bytes(&self) -> Vec<u8> {
        self.data.lock().unwrap().clone()
    }

    /// Counts one write against the budget: `Err(silent)` when the sink refuses it.
    fn admit(&mut self) -> Result<(), bool> {
        let Some(failure) = &mut self.failure else {
            return Ok(());
        };
        if failure.writes_left == 0 {
            return Err(failure.silent);
        }
        failure.writes_left -= 1;
        Ok(())
    }
}

impl AsyncWrite for Sink {
    fn poll_write(mut self: Pin<&mut Self>, _: &mut Context<'_>, bytes: &[u8]) -> Poll<std::io::Result<usize>> {
        match self.admit() {
            Err(true) => Poll::Ready(Ok(0)),
            Err(false) => Poll::Ready(Err(std::io::Error::other("sink failed"))),
            Ok(()) => {
                self.data.lock().unwrap().extend_from_slice(bytes);
                Poll::Ready(Ok(bytes.len()))
            }
        }
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// The one source type of the reader tests, for both the async and the sync readers: in-memory data that can answer
/// `Pending` once first, be interrupted before every read, or fail every read.
pub(crate) struct Source {
    data: Cursor<Vec<u8>>,
    pending_once: bool,
    interrupting: bool,
    interrupted_last: bool,
    broken: bool,
}

impl Source {
    pub(crate) fn new(data: &[u8]) -> Source {
        Source { data: Cursor::new(data.to_vec()), pending_once: false, interrupting: false, interrupted_last: false, broken: false }
    }

    /// A source whose first async read is `Pending`.
    pub(crate) fn pending_first(mut self) -> Source {
        self.pending_once = true;
        self
    }

    /// A source whose sync reads are interrupted before each successful one.
    pub(crate) fn interrupting(mut self) -> Source {
        self.interrupting = true;
        self
    }

    /// A source whose reads all fail.
    pub(crate) fn broken() -> Source {
        Source { broken: true, ..Source::new(&[]) }
    }
}

impl AsyncRead for Source {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        if self.broken {
            return Poll::Ready(Err(std::io::Error::other("source failed")));
        }
        if self.pending_once {
            self.pending_once = false;
            cx.waker().wake_by_ref();
            return Poll::Pending;
        }
        Pin::new(&mut self.data).poll_read(cx, buffer)
    }
}

impl Read for Source {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.broken {
            return Err(std::io::Error::other("source failed"));
        }
        if self.interrupting && !self.interrupted_last {
            self.interrupted_last = true;
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        self.interrupted_last = false;
        self.data.read(buffer)
    }
}
