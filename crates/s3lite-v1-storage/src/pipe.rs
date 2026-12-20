//! Bytes between a blocking reader and an async one, in chunks over a channel with a bound, so neither side runs far ahead.

use std::io::{self, Read};
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};
use tokio::sync::mpsc::{self, Receiver, Sender};

/// The most bytes in a chunk.
const CHUNK: usize = 64 * 1024;
/// The chunks that wait in the channel.
const DEPTH: usize = 4;

pub(crate) type Chunk = io::Result<Vec<u8>>;

pub(crate) fn channel() -> (Sender<Chunk>, Receiver<Chunk>) {
    mpsc::channel(DEPTH)
}

/// The chunk that is being given out, and how much of it is.
#[derive(Default)]
struct Held {
    bytes: Vec<u8>,
    used: usize,
}

impl Held {
    fn is_spent(&self) -> bool {
        self.used == self.bytes.len()
    }

    fn take(&mut self, chunk: Vec<u8>) {
        *self = Self { bytes: chunk, used: 0 };
    }

    /// Moves as much as both sides have; the count.
    fn give(&mut self, space: &mut [u8]) -> usize {
        let count = space.len().min(self.bytes.len() - self.used);
        space[..count].copy_from_slice(&self.bytes[self.used..self.used + count]);
        self.used += count;
        count
    }
}

/// The chunks of a channel as a blocking reader; the end of the channel is the end of the bytes.
pub(crate) struct SyncChunks {
    rx: Receiver<Chunk>,
    held: Held,
}

impl SyncChunks {
    pub(crate) fn new(rx: Receiver<Chunk>) -> Self {
        Self { rx, held: Held::default() }
    }
}

impl Read for SyncChunks {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.held.is_spent() {
            match self.rx.blocking_recv() {
                None => return Ok(0),
                Some(chunk) => self.held.take(chunk?),
            }
        }
        Ok(self.held.give(out))
    }
}

/// The chunks of a channel as an async reader; the end of the channel is the end of the bytes.
pub(crate) struct AsyncChunks {
    rx: Receiver<Chunk>,
    held: Held,
}

impl AsyncChunks {
    pub(crate) fn new(rx: Receiver<Chunk>) -> Self {
        Self { rx, held: Held::default() }
    }
}

impl AsyncRead for AsyncChunks {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, out: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.held.is_spent() {
            match this.rx.poll_recv(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => return Poll::Ready(Ok(())),
                Poll::Ready(Some(Ok(chunk))) => this.held.take(chunk),
                Poll::Ready(Some(Err(error))) => return Poll::Ready(Err(error)),
            }
        }
        let mut space = vec![0; out.remaining()];
        let count = this.held.give(&mut space);
        out.put_slice(&space[..count]);
        Poll::Ready(Ok(()))
    }
}

/// Sends the bytes of a blocking reader until its end or its first failure, or until nobody takes them any more; runs on
/// a thread that may block.
pub(crate) fn pump_out(mut source: impl Read, tx: &Sender<Chunk>) {
    let mut buffer = vec![0; CHUNK];
    loop {
        let chunk = match source.read(&mut buffer) {
            Ok(0) => return,
            Ok(count) => Ok(buffer[..count].to_vec()),
            Err(error) => Err(error),
        };
        let failed = chunk.is_err();
        if tx.blocking_send(chunk).is_err() || failed {
            return;
        }
    }
}

/// Sends the bytes of an async reader until its end or its first failure, or until nobody takes them any more.
pub(crate) async fn pump_in(source: &mut (dyn AsyncRead + Unpin + Send), tx: Sender<Chunk>) {
    let mut buffer = vec![0; CHUNK];
    loop {
        let chunk = match source.read(&mut buffer).await {
            Ok(0) => return,
            Ok(count) => Ok(buffer[..count].to_vec()),
            Err(error) => Err(error),
        };
        let failed = chunk.is_err();
        if tx.send(chunk).await.is_err() || failed {
            return;
        }
    }
}
