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
use crate::internal::ioutil::ioutil::io_write_closer::IoWriteCloser;
use crate::internal::ioutil::ioutil::copy_deadline::with_deadline;

// DeadlineWriter deadline writer with timeout
pub struct DeadlineWriter {
    pub write_closer: Arc<parking_lot::Mutex<Box<dyn IoWriteCloser>>>,
    pub timeout: Duration,
    pub err: Option<String>,
}

impl DeadlineWriter {
pub async fn write_from(&mut self, buffer: &[u8]) -> Result<usize> {
        if let Some(error) = &self.err {
            return Err(anyhow!(error.clone()));
        }

        let wc = self.write_closer.clone();
        let bytes = buffer.to_vec();
        let outcome = with_deadline::<usize, _, _>(CancellationToken::new(), self.timeout, move |_ctx| async move {
            let n = tokio::task::spawn_blocking(move || wc.lock().write(&bytes)).await??;
            Ok(n)
        })
        .await;
        self.err = outcome.as_ref().err().map(std::string::ToString::to_string);
        outcome
    }

// Close closer interface to close the underlying closer
    pub fn close(&mut self) -> Result<()> {
        let error = self.write_closer.lock().close();
        self.err = error.as_ref().err().map(std::string::ToString::to_string);
        if error.is_ok() {
            self.err = Some("we are closed".to_string()); // Avoids any reuse on the Write() side.
        }
        error
    }
}
