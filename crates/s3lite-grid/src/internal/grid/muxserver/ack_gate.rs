use std::sync::Arc;
use std::sync::atomic::Ordering;

// Opens once the mux ack is sent (sync.WaitGroup): the handler tasks of a stream wait for it.
#[derive(Clone)]
pub(super) struct AckGate {
    pub(super) notify: Arc<tokio::sync::Notify>,
    pub(super) done: Arc<std::sync::atomic::AtomicBool>,
}

impl AckGate {
pub(super) fn new() -> Self {
        Self { notify: Arc::new(tokio::sync::Notify::new()), done: Arc::new(std::sync::atomic::AtomicBool::new(false)) }
    }

pub(super) fn open(&self) {
        self.done.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

// wg.Wait()
    pub(super) async fn wait(&self) {
        loop {
            let n = self.notify.notified();
            if self.done.load(Ordering::SeqCst) {
                return;
            }
            n.await;
        }
    }
}
