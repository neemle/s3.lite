//! Test doubles shared by the unit tests: one scripted source and one scripted sink, so every generic function of the
//! crate is exercised through a single instantiation.
use std::collections::VecDeque;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// One step of a [`Script`]: bytes to hand out, or a failure.
pub(crate) enum Step {
    Data(&'static [u8]),
    Fail(&'static str),
    /// An `Interrupted` read that the caller is expected to retry.
    Interrupt,
}

/// A reader (blocking `io::Read` and `AsyncRead`) that plays its steps and then reports the end.
pub(crate) struct Script {
    steps: VecDeque<Step>,
}

impl Script {
    pub(crate) fn new(steps: Vec<Step>) -> Script {
        Script { steps: steps.into() }
    }

    pub(crate) fn data(bytes: &'static [u8]) -> Script {
        Script::new(vec![Step::Data(bytes)])
    }

    /// A script that serves `bytes` (kept alive for the rest of the test process).
    pub(crate) fn owned(bytes: Vec<u8>) -> Script {
        Script::data(Box::leak(bytes.into_boxed_slice()))
    }

    fn next(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self.steps.pop_front() {
            None => Ok(0),
            Some(Step::Fail(message)) => Err(io::Error::other(message)),
            Some(Step::Interrupt) => Err(io::ErrorKind::Interrupted.into()),
            Some(Step::Data(bytes)) => {
                let taken = bytes.len().min(buffer.len());
                buffer[..taken].copy_from_slice(&bytes[..taken]);
                if taken < bytes.len() {
                    self.steps.push_front(Step::Data(&bytes[taken..]));
                }
                Ok(taken)
            }
        }
    }
}

impl io::Read for Script {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.next(buffer)
    }
}

impl AsyncRead for Script {
    fn poll_read(self: Pin<&mut Self>, _cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let taken = this.next(buffer.initialize_unfilled())?;
        buffer.advance(taken);
        Poll::Ready(Ok(()))
    }
}

/// An `AsyncWrite` that records what it accepted and fails once `fail_after` bytes were taken.
#[derive(Default)]
pub(crate) struct Sink {
    pub(crate) got: Vec<u8>,
    pub(crate) fail_after: Option<usize>,
}

impl AsyncWrite for Sink {
    fn poll_write(self: Pin<&mut Self>, _cx: &mut Context<'_>, buffer: &[u8]) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if this.fail_after.is_some_and(|limit| this.got.len() >= limit) {
            return Poll::Ready(Err(io::Error::other("sink failed")));
        }
        this.got.extend_from_slice(buffer);
        Poll::Ready(Ok(buffer.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}
