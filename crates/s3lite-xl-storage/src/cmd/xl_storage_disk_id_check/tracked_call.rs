use crate::internal::ioutil as xioutil;
use crate::prelude::{Error, Result};
use std::time::Duration;
use s3lite_ctx::Ctx;
use std::future::Future;
use crate::cmd::xl_storage_disk_id_check::DoneFunc;

/// One call of the drive that is tracked for its health and its metrics: the context to call with and the end of the
/// call, which reports the outcome.
pub(crate) struct TrackedCall<'a> {
    pub ctx: Ctx,
    pub(super) done: DoneFunc<'a>,
    pub(super) timeout: Duration,
}

impl TrackedCall<'_> {
/// Ends the call: the outcome of `result`, with the number of bytes it moved, goes to the health and the metrics.
    pub(crate) fn finish<T>(self, size: i64, result: Result<T>) -> Result<T> {
        self.end(size, result.as_ref().err());
        result
    }

/// Ends the call with the outcome `err` (none for a success).
    pub(crate) fn end(self, size: i64, err: Option<&Error>) {
        (self.done)(size, err);
    }

/// Runs `work` on a task of its own that is abandoned when the drive does not answer within its deadline, and ends
    /// the call with the size `size_of` finds in the outcome. The context of an abandoned call is cancelled, so that
    /// work that resumes later can tell that nobody waits for it.
    pub(crate) async fn deadline<T, Fut>(
        self, size_of: impl FnOnce(&Result<T>) -> i64, work: impl FnOnce(Ctx) -> Fut + Send + 'static,
    ) -> Result<T>
    where
        T: Send + 'static,
        Fut: Future<Output = Result<T>> + Send + 'static,
    {
        let work_ctx = self.ctx.child();
        let abandoned = work_ctx.clone();
        let result = xioutil::with_deadline::<T, _, _>(self.ctx.to_token().clone(), self.timeout, move |_| work(work_ctx)).await;
        if result.is_err() {
            abandoned.cancel();
        }
        let size = size_of(&result);
        self.finish(size, result)
    }
}
