//! The handles the composition root owns for the lifetime of one server run: the log-rotate
//! output. It was a `globalLoggerOutput` static; now `serverMain` creates one [`RootHandles`]
//! and passes clones to the tasks that need them (the signal handler and the logger start-up).
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use parking_lot::Mutex;
use std::sync::Arc;

/// The writer the logger rotates into (closed on exit).
pub type LoggerOutput = Arc<dyn io_WriteCloser>;

/// Shared, clonable handles of one server run. Clones see the same slots.
#[derive(Clone, Default)]
pub struct RootHandles {
    logger_output: Arc<Mutex<Option<LoggerOutput>>>,
}

impl RootHandles {
    /// The log-rotate output that `handleSignals` closes before the process exits.
    pub fn logger_output(&self) -> Option<LoggerOutput> {
        self.logger_output.lock().clone()
    }

    pub fn set_logger_output(&self, out: Option<LoggerOutput>) {
        *self.logger_output.lock() = out;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clones_share_the_slots_and_new_handles_start_empty() {
        let handles = RootHandles::default();
        let clone = handles.clone();
        assert!(handles.logger_output().is_none());

        clone.set_logger_output(Some(Arc::new(osStderr)));
        assert!(handles.logger_output().is_some());

        assert!(RootHandles::default().logger_output().is_none(), "two runs do not share handles");
    }
}
