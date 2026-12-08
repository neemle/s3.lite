use crate::prelude::Result;
use std::sync::Arc;
use crate::NotificationPeerErr;
use crate::pkg::net as xnet;
use futures::future::BoxFuture;
use crate::pkg::workers;
use s3lite_ctx::Ctx;
use crate::notification::peer_call::PeerCall;

// A NotificationGroup is a collection of goroutines working on subtasks that are part of
// the same overall task.
//
// A zero NotificationGroup is valid and does not cancel on error.
pub(crate) struct NotificationGroup {
    pub workers: Arc<workers::Workers>,
    pub errs: Arc<parking_lot::Mutex<Vec<NotificationPeerErr>>>,
    pub retry_count: i32,
}

impl NotificationGroup {
// WithRetries sets the retry count for all function calls from the Go method.
    pub(crate) fn with_retries(mut self, retry_count: i32) -> NotificationGroup {
        self.retry_count = retry_count;
        self
    }

// Wait blocks until all function calls from the Go method have returned, then
    // returns the slice of errors from all function calls.
    pub async fn wait(&self) -> Vec<NotificationPeerErr> {
        self.workers.wait().await;
        std::mem::take(&mut *self.errs.lock())
    }

// Go calls the given function in a new goroutine.
    //
    // The first call to return a non-nil error will be
    // collected in errs slice and returned by Wait().
    pub async fn spawn<F>(&self, ctx: &Ctx, call: F, index: usize, address: xnet::Host)
    where
        F: Fn() -> BoxFuture<'static, Result<()>> + Send + Sync + 'static,
    {
        self.workers.take().await;
        let peer_call = PeerCall { workers: self.workers.clone(), errs: self.errs.clone(), attempts: self.retry_count, ctx: ctx.clone(), index, address };
        tokio::spawn(async move { peer_call.run(&call).await });
    }
}
