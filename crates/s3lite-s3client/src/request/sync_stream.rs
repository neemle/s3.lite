use bytes::Bytes;
use parking_lot::Mutex;

/// reqwest streaming body wrapper that is Sync (the inner stream is only ever polled by one task).
pub(super) struct SyncStream(pub(super) Mutex<std::pin::Pin<Box<dyn futures::Stream<Item = std::result::Result<Bytes, std::io::Error>> + Send>>>);

impl futures::Stream for SyncStream {
    type Item = std::result::Result<Bytes, std::io::Error>;
    fn poll_next(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<Option<Self::Item>> {
        self.0.lock().as_mut().poll_next(cx)
    }
}
