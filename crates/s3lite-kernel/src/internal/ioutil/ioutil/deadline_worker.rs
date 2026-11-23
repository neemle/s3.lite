use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use std::future::Future;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicI64, Ordering};
use futures::FutureExt;
use tokio_util::sync::CancellationToken;
use crate::domain::kernel::bpool;
use s3lite_sysio::disk;
use s3lite_rt::io::IoCloser;
use crate::internal::ioutil::ioutil::copy_deadline::with_deadline;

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
