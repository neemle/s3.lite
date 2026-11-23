use std::sync::atomic::{AtomicI64, Ordering};

// sync.WaitGroup
#[derive(Default)]
pub struct WaitGroup {
    pub n: AtomicI64,
    pub notify: tokio::sync::Notify,
}

impl WaitGroup {
pub fn add_entry(&self, delta: i64) {
        let total = self.n.fetch_add(delta, Ordering::SeqCst) + delta;
        if total <= 0 {
            self.notify.notify_waiters();
        }
    }

pub fn done(&self) {
        self.add_entry(-1);
    }

pub async fn wait(&self) {
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.n.load(Ordering::SeqCst) <= 0 {
                return;
            }
            notified.await;
        }
    }
}
