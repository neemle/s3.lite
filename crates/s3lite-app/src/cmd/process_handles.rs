//! The handles the composition root owns for the lifetime of one server run: the console server and the log-rotate
//! output. They were `globalConsoleSrv` and `globalLoggerOutput` statics; now `serverMain` creates one [`RootHandles`]
//! and passes clones to the tasks that need them (the signal handler and the console start-up).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use parking_lot::{Mutex, RwLock};
use std::sync::Arc;

pub type ConsoleServer = s3lite_console::shims::console::api::Server;

/// The writer the logger rotates into (closed on exit).
pub type LoggerOutput = Arc<dyn io_WriteCloser>;

/// Shared, clonable handles of one server run. Clones see the same slots.
#[derive(Clone, Default)]
pub struct RootHandles {
    console: Arc<RwLock<Option<Arc<ConsoleServer>>>>,
    logger_output: Arc<Mutex<Option<LoggerOutput>>>,
}

impl RootHandles {
    /// The console server, `None` until the console has been configured (or when it is disabled).
    pub fn console(&self) -> Option<Arc<ConsoleServer>> {
        self.console.read().clone()
    }

    pub fn set_console(&self, srv: Option<Arc<ConsoleServer>>) {
        *self.console.write() = srv;
    }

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
    use s3lite_console::shims::console_operations::NewConsoleAPI;
    use s3lite_console::shims::consoleapi::NewServer;

    #[test]
    fn clones_share_the_slots_and_new_handles_start_empty() {
        let handles = RootHandles::default();
        let clone = handles.clone();
        assert!(handles.console().is_none() && handles.logger_output().is_none());

        clone.set_console(Some(Arc::new(NewServer(NewConsoleAPI(())))));
        assert!(handles.console().is_some(), "a clone sees the console set through another clone");
        handles.set_console(None);
        assert!(clone.console().is_none());

        clone.set_logger_output(Some(Arc::new(osStderr)));
        assert!(handles.logger_output().is_some());

        assert!(RootHandles::default().console().is_none(), "two runs do not share handles");
    }
}
