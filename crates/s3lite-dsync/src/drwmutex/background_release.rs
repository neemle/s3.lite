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
use crate::drwmutex::release_lock::release_all;
use crate::drwmutex::release_target::ReleaseTarget;

// Everything the background unlock task needs: the lockers, who owns the locks and how to wait between the attempts.
pub(super) struct BackgroundRelease {
    pub(super) clnt: Arc<Dsync>,
    pub(super) rest_clnts: Vec<Option<Arc<dyn NetLocker>>>,
    pub(super) rel: ReleaseTarget,
    pub(super) retry_min: Duration,
    pub(super) started: tokio::time::Instant,
}

impl BackgroundRelease {
// Releases `locks` until enough lockers let go or the unlock call timeout passed.
    pub(super) async fn run(&self, ctx: &CancellationToken, mut locks: Vec<String>) {
        while !release_all(ctx, &self.clnt, &mut locks, &self.rest_clnts, &self.rel).await {
            let f: f64 = rand::rng().random();
            tokio::time::sleep(Duration::from_nanos((f * self.retry_min.as_nanos() as f64) as u64)).await;
            // If we have been waiting for more than the force unlock timeout, return
            // Remotes will have canceled due to the missing refreshes anyway.
            if self.started.elapsed() > self.clnt.timeouts.unlock_call {
                return;
            }
        }
    }
}
