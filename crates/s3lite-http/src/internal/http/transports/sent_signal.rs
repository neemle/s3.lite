use bytes::Bytes;
use s3lite_kernel::domain::kernel::roundtrip::ReqBody;

// sentSignal - reports when the request body has been fully handed to the connection (or failed).
pub(super) struct SentSignal {
    pub(super) inner: ReqBody,
    pub(super) tx: Option<tokio::sync::oneshot::Sender<()>>,
}

impl SentSignal {
pub(super) fn new(inner: ReqBody, sender: tokio::sync::oneshot::Sender<()>) -> SentSignal {
        SentSignal { inner, tx: Some(sender) }
    }
}

impl hyper::body::Body for SentSignal {
    type Data = Bytes;
    type Error = std::io::Error;
    fn poll_frame(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<Option<std::result::Result<hyper::body::Frame<Bytes>, std::io::Error>>> {
        let this = &mut *self;
        let polled = std::pin::Pin::new(&mut this.inner).poll_frame(cx);
        if let std::task::Poll::Ready(None) | std::task::Poll::Ready(Some(Err(_))) = &polled
            && let Some(sender) = this.tx.take() {
                let _ = sender.send(());
            }
        polled
    }
    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }
    fn size_hint(&self) -> hyper::body::SizeHint {
        self.inner.size_hint()
    }
}

impl Drop for SentSignal {
    fn drop(&mut self) {
        if let Some(sender) = self.tx.take() {
            let _ = sender.send(());
        }
    }
}

#[cfg(test)]
mod tests;
