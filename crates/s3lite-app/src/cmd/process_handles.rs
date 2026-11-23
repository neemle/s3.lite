//! The handles the composition root owns for the lifetime of one server run: the log-rotate
//! output and the function that starts the process again. It was a `globalLoggerOutput` static; now
//! `serverMain` creates one [`RootHandles`] and passes clones to the tasks that need them (the signal handler and the
//! logger start-up).
#![warn(unused_must_use)]
use crate::cmd::server_main::{IoWriteCloser, OsStderr};
use s3lite_services::cmd::cfg;
use s3lite_erasure::prelude::Engine as _;
use s3lite_ports::prelude::Engine as _;
use s3lite_services::cmd::Engine as _;
use s3lite_types::prelude::Engine as _;
use s3lite_xl_storage::prelude::Engine as _;
use std::io::Write as _;
use parking_lot::Mutex;
use std::sync::Arc;

/// The writer the logger rotates into (closed on exit).
pub(crate) type LoggerOutput = Arc<dyn IoWriteCloser>;

/// Starts the process again with the same arguments; it only returns when that failed. The binary hands in the real one
/// (`restart_process`, an exec of the binary), a test hands in a recorder.
pub type RestartFn = fn() -> anyhow::Result<()>;

/// Shared, clonable handles of one server run. Clones see the same slots.
#[derive(Clone)]
pub(crate) struct RootHandles {
    logger_output: Arc<Mutex<Option<LoggerOutput>>>,
    restart: RestartFn,
}

impl RootHandles {
    pub(crate) fn new(restart: RestartFn) -> RootHandles {
        RootHandles { logger_output: Arc::new(Mutex::new(None)), restart }
    }

    /// The log-rotate output that the signal handler closes before the process exits.
    pub(crate) fn logger_output(&self) -> Option<LoggerOutput> {
        self.logger_output.lock().clone()
    }

    pub(crate) fn set_logger_output(&self, out: LoggerOutput) {
        *self.logger_output.lock() = Some(out);
    }

    /// Starts the process again; an error means it did not start.
    pub(crate) fn restart(&self) -> anyhow::Result<()> {
        (self.restart)()
    }
}

#[cfg(test)]
mod tests;
