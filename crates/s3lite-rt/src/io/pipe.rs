//! The one in-process byte pipe: a bounded channel of chunks. The write half is an `AsyncWrite`, the read half an
//! `AsyncRead` (`tokio_util::io::StreamReader` over the channel). A writer that fails hands the error to the reader as
//! the last item (`PipeWriter::finish(Some(err))`); a reader that goes away (dropped or closed through its
//! `PipeHandle`) makes the next write fail with `BrokenPipe`.
use bytes::Bytes;
use futures::Stream;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::mpsc;
use tokio_util::io::StreamReader;
use tokio_util::sync::PollSender;

type Item = io::Result<Bytes>;
/// The receiver and the waker of the reader that is waiting on it: `close` takes the receiver away and wakes that reader
/// (a dropped receiver would never wake it).
struct ReadSide {
    rx: Option<mpsc::Receiver<Item>>,
    waker: Option<std::task::Waker>,
}

type SharedRx = Arc<Mutex<ReadSide>>;

/// Set once the writer is finished (`finish`, or dropped); `PipeHandle::close_and_wait` blocks on it.
#[derive(Default)]
struct Done {
    flag: Mutex<bool>,
    cv: Condvar,
}

impl Done {
    fn set(&self) {
        *self.flag.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.cv.notify_all();
    }

    fn wait(&self) {
        let guard = self.flag.lock().unwrap_or_else(PoisonError::into_inner);
        drop(self.cv.wait_while(guard, |finished| !*finished).unwrap_or_else(PoisonError::into_inner));
    }
}

/// The chunks of the channel as a `Stream`; the receiver can be taken away by `PipeHandle::close`.
struct Chunks(SharedRx);

impl Stream for Chunks {
    type Item = Item;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Item>> {
        let mut side = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let poll = match side.rx.as_mut() {
            Some(receiver) => receiver.poll_recv(cx),
            None => return Poll::Ready(Some(Err(io::Error::new(io::ErrorKind::BrokenPipe, "pipe closed")))),
        };
        if poll.is_pending() {
            side.waker = Some(cx.waker().clone());
        }
        poll
    }
}

/// Read half.
pub struct PipeReader {
    inner: StreamReader<Chunks, Bytes>,
    rx: SharedRx,
    done: Arc<Done>,
}

impl AsyncRead for PipeReader {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buffer)
    }
}

impl PipeReader {
    /// A handle that closes the read half from elsewhere (a cleanup callback) and can wait for the writer.
    pub fn handle(&self) -> PipeHandle {
        PipeHandle { rx: self.rx.clone(), done: self.done.clone() }
    }
}

/// Closes a pipe from the reader side without owning the reader.
#[derive(Clone)]
pub struct PipeHandle {
    rx: SharedRx,
    done: Arc<Done>,
}

impl PipeHandle {
    /// Drops the receiver: the writer's next write (or a write blocked on a full channel) fails with `BrokenPipe`.
    pub fn close(&self) {
        let mut side = self.rx.lock().unwrap_or_else(PoisonError::into_inner);
        side.rx.take();
        if let Some(w) = side.waker.take() {
            w.wake();
        }
    }

    /// `close`, then blocks until the writer has finished, so the producer has stopped touching its sources.
    pub fn close_and_wait(&self) {
        self.close();
        crate::blocking(|| self.done.wait());
    }
}

/// Write half.
pub struct PipeWriter {
    tx: PollSender<Item>,
    done: Arc<Done>,
}

impl PipeWriter {
    /// Ends the stream: a clean end for `None`, otherwise the reader fails with `err` after the data written so far.
    pub async fn finish(self, err: Option<io::Error>) {
        self.finisher().finish(err).await;
    }

    /// The part of the writer that can end the stream while something else (a compressor) owns the `AsyncWrite`.
    pub fn finisher(&self) -> PipeFinisher {
        PipeFinisher { tx: self.tx.get_ref().cloned(), done: self.done.clone() }
    }
}

/// Ends a pipe on behalf of its writer; the reader sees the end once every writer handle is gone.
pub struct PipeFinisher {
    tx: Option<mpsc::Sender<Item>>,
    done: Arc<Done>,
}

impl PipeFinisher {
    pub async fn finish(self, err: Option<io::Error>) {
        if let (Some(err), Some(sender)) = (err, &self.tx) {
            let _ = sender.send(Err(err)).await;
        }
        self.done.set();
    }
}

impl Drop for PipeWriter {
    fn drop(&mut self) {
        self.done.set();
    }
}

impl AsyncWrite for PipeWriter {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &[u8]) -> Poll<io::Result<usize>> {
        if buffer.is_empty() {
            return Poll::Ready(Ok(0));
        }
        // A reserved permit cannot be refused by `send_item`, so both failures are the closed channel.
        let reserved = match self.tx.poll_reserve(cx) {
            Poll::Pending => return Poll::Pending,
            Poll::Ready(reserved) => reserved,
        };
        let sent = reserved.and_then(|()| self.tx.send_item(Ok(Bytes::copy_from_slice(buffer))));
        Poll::Ready(sent.map(|()| buffer.len()).map_err(|_| io::ErrorKind::BrokenPipe.into()))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.tx.close();
        Poll::Ready(Ok(()))
    }
}

/// A pipe that buffers up to `chunks` writes.
pub fn pipe(chunks: usize) -> (PipeReader, PipeWriter) {
    let (sender, receiver) = mpsc::channel(chunks.max(1));
    let receiver: SharedRx = Arc::new(Mutex::new(ReadSide { rx: Some(receiver), waker: None }));
    let done = Arc::new(Done::default());
    let reader = PipeReader { inner: StreamReader::new(Chunks(receiver.clone())), rx: receiver, done: done.clone() };
    (reader, PipeWriter { tx: PollSender::new(sender), done })
}

/// Runs `produce` on a task, writing into a new pipe, and ends the pipe with its result: the reader sees the bytes
/// written so far and then the error of `produce`, or a clean end. The handle closes the pipe from the reader side.
pub fn spawn_pipe<F>(chunks: usize, produce: F) -> (PipeReader, PipeHandle)
where
    F: for<'a> FnOnce(&'a mut PipeWriter) -> futures::future::BoxFuture<'a, io::Result<()>> + Send + 'static,
{
    let (reader, mut writer) = pipe(chunks);
    let handle = reader.handle();
    tokio::spawn(async move {
        let res = produce(&mut writer).await;
        writer.finish(res.err()).await;
    });
    (reader, handle)
}
