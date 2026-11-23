use parking_lot::Mutex as PMutex;
use crate::dsync::Dsync;
use crate::utils::backoff_wait;
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use crate::lock_args::LockArgs;
use crate::locker::NetLocker;
use rand::RngExt;
use anyhow::anyhow;
use crate::prelude::Result;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use crate::drwmutex::cancel_func::CancelFunc;
use crate::drwmutex::log_lock::{force_unlock, refresh_lock};

// The refresh of a held lock: every `interval` the lockers are asked whether they still know the lock.
pub(super) struct LockRefresher {
    pub(super) clnt: Arc<Dsync>,
    pub(super) interval: Duration,
    pub(super) id: String,
    pub(super) source: String,
    pub(super) quorum: isize,
    pub(super) lock_loss_callback: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl LockRefresher {
// Refreshes until `ctx` is cancelled or the lock is lost.
    pub(super) async fn run(self, ctx: CancellationToken) {
        let _cancel = CancelFunc(ctx.clone()); // defer cancel()

        let refresh_timer = tokio::time::sleep(self.interval);
        tokio::pin!(refresh_timer);

        loop {
            let ticked = tokio::select! {
                _ = ctx.cancelled() => false,
                _ = &mut refresh_timer => true,
            };
            if !ticked || self.lock_lost(&ctx).await {
                return;
            }
            refresh_timer.as_mut().reset(tokio::time::Instant::now() + self.interval);
        }
    }

// One refresh round: true when the lock has no quorum anymore, it is then cleaned locally and in the remote nodes
    // and the caller is told through the lock loss callback.
    async fn lock_lost(&self, ctx: &CancellationToken) -> bool {
        let Ok(true) = refresh_lock(ctx, &self.clnt, &self.id, &self.source, self.quorum).await else {
            return false;
        };
        // Clean the lock locally and in remote nodes
        force_unlock(ctx, &self.clnt, &self.id).await;
        // Execute the caller lock loss callback
        if let Some(cb) = &self.lock_loss_callback {
            cb();
        }
        true
    }
}
