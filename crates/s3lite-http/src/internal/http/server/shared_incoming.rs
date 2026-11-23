
// sharedIncoming - AsyncRead handle on the request body stream; every clone reads the same stream.
pub(super) struct SharedIncoming(pub(super) std::sync::Arc<std::sync::Mutex<std::pin::Pin<Box<dyn tokio::io::AsyncRead + Send>>>>, pub(super) std::sync::Arc<std::sync::atomic::AtomicBool>);

impl SharedIncoming {
// was_polled - did anybody read from the body stream (the service, or the drain)?
    pub(super) fn was_polled(&self) -> bool {
        self.1.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl tokio::io::AsyncRead for SharedIncoming {
    fn poll_read(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        self.1.store(true, std::sync::atomic::Ordering::SeqCst);
        let mut guard = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.as_mut().poll_read(cx, buffer)
    }
}
