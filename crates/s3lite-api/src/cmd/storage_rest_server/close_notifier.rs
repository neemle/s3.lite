use crate::prelude::*;
use std::pin::Pin;
use std::task::Poll;
use tokio::io::{AsyncRead, ReadBuf};
use tokio_util::sync::CancellationToken;

// closeNotifier is itself a ReadCloser that will notify when either an error occurs or
// the Close() function is called.
pub(crate) struct CloseNotifier {
    pub rc: Box<dyn AsyncRead + Unpin + Send>,
    pub done: Option<CancellationToken>,
}

impl AsyncRead for CloseNotifier {
    // func (c *closeNotifier) Read(p []byte) (n int, err error)
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let before = buffer.filled().len();
        let polled = Pin::new(&mut self.rc).poll_read(cx, buffer);
        match &polled {
            Poll::Ready(Ok(())) => {
                // io.EOF is also an error in the reference terms
                if buffer.filled().len() == before && buffer.remaining() > 0
                    && let Some(done) = self.done.take() {
                        done.cancel(); // xioutil.SafeClose(c.done)
                    }
            }
            Poll::Ready(Err(_)) => {
                if let Some(done) = self.done.take() {
                    done.cancel();
                }
            }
            Poll::Pending => {}
        }
        polled
    }
}

impl CloseNotifier {
pub fn close(&mut self) -> Result<()> {
        if let Some(done) = self.done.take() {
            done.cancel(); // xioutil.SafeClose(c.done)
        }
        Ok(()) // c.rc.Close() -- dropped with the notifier
    }
}
