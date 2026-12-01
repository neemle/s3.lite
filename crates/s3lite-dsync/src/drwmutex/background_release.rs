use crate::dsync::Dsync;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use crate::locker::NetLocker;
use rand::RngExt;
use crate::drwmutex::release_all;
use crate::drwmutex::ReleaseTarget;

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
        let deadline = self.started + self.clnt.timeouts.unlock_call;
        let release = async {
            while !release_all(ctx, &self.clnt, &mut locks, &self.rest_clnts, &self.rel).await {
                let jitter: f64 = rand::rng().random();
                tokio::time::sleep(Duration::from_nanos((jitter * self.retry_min.as_nanos() as f64) as u64)).await;
            }
        };
        // Remaining grants expire on their peers once refreshing has stopped.
        let _ = tokio::time::timeout_at(deadline, release).await;
    }
}

#[cfg(test)]
mod tests;
