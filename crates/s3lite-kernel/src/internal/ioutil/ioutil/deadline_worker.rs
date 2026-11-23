use crate::prelude::Result;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use crate::internal::ioutil::ioutil::with_deadline;

// DeadlineWorker implements the deadline/timeout resiliency pattern.
pub struct DeadlineWorker {
    pub timeout: Duration,
}

impl DeadlineWorker {
// Run runs the given function, passing it a stopper channel. If the deadline passes before
    // the function finishes executing, Run returns context.DeadlineExceeded to the caller.
    // channel so that the work function can attempt to exit gracefully.
    // Multiple calls to Run will run independently of each other.
    pub async fn run(&self, work: impl FnOnce() -> Result<()> + Send + 'static) -> Result<()> {
        with_deadline::<(), _, _>(CancellationToken::new(), self.timeout, move |_ctx| async move { work() }).await
    }
}
