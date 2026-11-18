//! Read-ahead for a source that is slower than its consumer: a background reader fills fixed-size blocks into a bounded
//! queue, so the consumer finds the next block ready (two buffers keep one block in hand while the next is read).
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

type Block = io::Result<Vec<u8>>;

/// The consumer end of a read-ahead: an `AsyncRead` over the blocks the background reader produced. Dropping it stops
/// the reader.
pub struct ReadAhead {
    rx: mpsc::Receiver<Block>,
    cur: Vec<u8>,
    pos: usize,
    done: bool,
    abort: Option<AbortHandle>,
}

impl ReadAhead {
    /// Reads `src` on a spawned task (needs a tokio runtime) in blocks of `size` bytes, with `buffers` blocks in flight
    /// (at least 2: one being filled, the others queued).
    pub fn spawn_async<R: AsyncRead + Send + Unpin + 'static>(source: R, buffers: usize, size: usize) -> ReadAhead {
        let (sender, receiver) = mpsc::channel(queue_len(buffers));
        let task = tokio::spawn(pump_async(source, sender, size));
        ReadAhead { rx: receiver, cur: Vec::new(), pos: 0, done: false, abort: Some(task.abort_handle()) }
    }

    /// Reads the blocking `src` on a dedicated thread, otherwise like `spawn_async`.
    pub fn spawn_blocking<R: io::Read + Send + 'static>(source: R, buffers: usize, size: usize) -> ReadAhead {
        let (sender, receiver) = mpsc::channel(queue_len(buffers));
        std::thread::spawn(move || pump_blocking(source, sender, size));
        ReadAhead { rx: receiver, cur: Vec::new(), pos: 0, done: false, abort: None }
    }
}

async fn pump_async<R: AsyncRead + Unpin>(mut source: R, sender: mpsc::Sender<Block>, size: usize) {
    loop {
        let mut block = vec![0u8; size.max(1)];
        let (n, status) = fill_async(&mut source, &mut block).await;
        block.truncate(n);
        if n > 0 && sender.send(Ok(block)).await.is_err() {
            return;
        }
        match status {
            Status::Full => {}
            Status::End => return,
            Status::Failed(error) => return drop(sender.send(Err(error)).await),
        }
    }
}

fn pump_blocking<R: io::Read>(mut source: R, sender: mpsc::Sender<Block>, size: usize) {
    loop {
        let mut block = vec![0u8; size.max(1)];
        let (n, status) = fill_blocking(&mut source, &mut block);
        block.truncate(n);
        if n > 0 && sender.blocking_send(Ok(block)).is_err() {
            return;
        }
        match status {
            Status::Full => {}
            Status::End => return,
            Status::Failed(error) => return drop(sender.blocking_send(Err(error))),
        }
    }
}

impl Drop for ReadAhead {
    fn drop(&mut self) {
        if let Some(abort_handle) = &self.abort {
            abort_handle.abort();
        }
    }
}

fn queue_len(buffers: usize) -> usize {
    buffers.saturating_sub(1).max(1)
}

/// How a block fill ended.
enum Status {
    Full,
    End,
    Failed(io::Error),
}

/// Fills `buf` from `src`: the byte count and how the fill ended.
async fn fill_async<R: AsyncRead + Unpin>(source: &mut R, buffer: &mut [u8]) -> (usize, Status) {
    let mut n = 0;
    while n < buffer.len() {
        match source.read(&mut buffer[n..]).await {
            Ok(0) => return (n, Status::End),
            Ok(k) => n += k,
            Err(error) => return (n, Status::Failed(error)),
        }
    }
    (n, Status::Full)
}

fn fill_blocking<R: io::Read>(source: &mut R, buffer: &mut [u8]) -> (usize, Status) {
    let mut n = 0;
    while n < buffer.len() {
        match source.read(&mut buffer[n..]) {
            Ok(0) => return (n, Status::End),
            Ok(k) => n += k,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return (n, Status::Failed(error)),
        }
    }
    (n, Status::Full)
}

impl AsyncRead for ReadAhead {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        while buffer.remaining() > 0 {
            if this.pos < this.cur.len() {
                let n = buffer.remaining().min(this.cur.len() - this.pos);
                buffer.put_slice(&this.cur[this.pos..this.pos + n]);
                this.pos += n;
                return Poll::Ready(Ok(()));
            }
            if this.done {
                return Poll::Ready(Ok(()));
            }
            match this.rx.poll_recv(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Some(Ok(block))) => {
                    this.cur = block;
                    this.pos = 0;
                }
                Poll::Ready(Some(Err(error))) => {
                    this.done = true;
                    return Poll::Ready(Err(error));
                }
                Poll::Ready(None) => this.done = true,
            }
        }
        Poll::Ready(Ok(()))
    }
}

#[cfg(test)]
mod tests;
