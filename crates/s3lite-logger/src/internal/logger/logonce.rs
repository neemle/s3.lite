//! PORT OF go-src/internal/logger/logonce.go (158 lines)
#![warn(unused_must_use)]
use crate::internal::logger::console::error;
use crate::internal::logger::logger::{console_log_if, log_if_error};
use crate::internal::logger::utils::{AsLogErr, is_ignored_error};
use s3lite_ctx::Ctx;
use base64::Engine as _;
use crate::internal::logger::reqinfo::ReqInfoPtr as _;
use crate::internal::store::Store as _;
use crate::prelude::Error;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use std::sync::LazyLock;

// LogOnce provides the function type for logger.LogOnceIf() function
pub type LogOnce = Arc<dyn Fn(&Ctx, Option<&Error>, &str, &[&str]) + Send + Sync>;

// Holds a map of recently logged errors: the id of a group of related messages and the text of the error logged for it.
pub struct LogOnceType {
    pub id_map: parking_lot::Mutex<HashMap<String, String>>,
}

// Where an error is reported from: the subsystem, the identifier of the related log messages and the error kinds.
pub struct OnceSite<'a> {
    pub subsystem: &'a str,
    pub id: &'a str,
    pub err_kind: &'a [&'a str],
}

impl LogOnceType {
    pub fn log_once_console_if(&self, ctx: &Ctx, err: &Error, site: &OnceSite<'_>) {
        if self.is_new_error(err, site.id) {
            console_log_if(ctx, site.subsystem, err, site.err_kind);
        }
    }

    // One log message per error.
    pub fn log_once_if(&self, ctx: &Ctx, err: &Error, site: &OnceSite<'_>) {
        if self.is_new_error(err, site.id) {
            log_if_error(ctx, site.subsystem, err, site.err_kind);
        }
    }

    // isNewError records `err` under `id`; false when the same error was recorded for `id` before. A different error is
    // logged again and the record stays (as ported).
    fn is_new_error(&self, err: &Error, id: &str) -> bool {
        let error_text = unwrap_errs(err);
        let mut id_map = self.id_map.lock();
        match id_map.get(id) {
            Some(recorded) => *recorded != error_text,
            None => {
                id_map.insert(id.to_string(), error_text);
                true
            }
        }
    }

    // Starts a map that forgets everything every `interval`, so that the log message is printed again for the user to
    // notice. The cleanup thread ends (the handle joins it) once the last handle of the map is dropped.
    pub fn start(interval: Duration) -> (Arc<LogOnceType>, std::thread::JoinHandle<()>) {
        let once = Arc::new(LogOnceType { id_map: parking_lot::Mutex::new(HashMap::new()) });
        let weak = Arc::downgrade(&once);
        let cleanup = std::thread::spawn(move || Self::forget_every(&weak, interval)); // go l.cleanupRoutine()
        (once, cleanup)
    }

    // The cleanup loop: clears the map every `interval` and ends once the map has no other owner.
    fn forget_every(weak: &std::sync::Weak<LogOnceType>, interval: Duration) {
        loop {
            std::thread::sleep(interval);
            let Some(once) = weak.upgrade() else { return };
            once.id_map.lock().clear();
        }
    }
}

pub const UNWRAP_ERRS_DEPTH: usize = 3;

// unwrapErrs: the text of the leaf error `UNWRAP_ERRS_DEPTH` levels down. A chain that ends within the depth is keyed
// by the top error itself (kept as ported).
pub fn unwrap_errs(err: &Error) -> String {
    let mut causes = err.chain().skip(UNWRAP_ERRS_DEPTH - 1);
    match (causes.next(), causes.next()) {
        (Some(leaf), Some(_)) => leaf.to_string(),
        _ => err.to_string(),
    }
}

// The cleanup interval of the process-wide map: every hour.
const CLEANUP_INTERVAL: Duration = Duration::from_hours(1);

pub static LOG_ONCE: LazyLock<Arc<LogOnceType>> = LazyLock::new(|| LogOnceType::start(CLEANUP_INTERVAL).0);

// LogOnceIf - Logs notification errors - once per error.
// id is a unique identifier for related log messages, refer to cmd/notification.go
// on how it is used.
pub fn log_once_if(ctx: &Ctx, subsystem: &str, error: impl AsLogErr, id: &str, err_kind: &[&str]) {
    log_once_if_option(ctx, subsystem, error.as_log_err(), id, err_kind);
}

// The logic of `log_once_if` once the error argument is a plain option.
pub(crate) fn log_once_if_option(ctx: &Ctx, subsystem: &str, error: Option<&Error>, id: &str, err_kind: &[&str]) {
    let Some(error) = error.filter(|error| !is_ignored_error(error)) else { return };
    LOG_ONCE.log_once_if(ctx, error, &OnceSite { subsystem, id, err_kind });
}

// LogOnceConsoleIf - similar to LogOnceIf but exclusively only logs to console target.
pub fn log_once_console_if(ctx: &Ctx, subsystem: &str, error: impl AsLogErr, id: &str, err_kind: &[&str]) {
    log_once_console_if_option(ctx, subsystem, error.as_log_err(), id, err_kind);
}

// The logic of `log_once_console_if` once the error argument is a plain option.
pub(crate) fn log_once_console_if_option(ctx: &Ctx, subsystem: &str, error: Option<&Error>, id: &str, err_kind: &[&str]) {
    let Some(error) = error.filter(|error| !is_ignored_error(error)) else { return };
    LOG_ONCE.log_once_console_if(ctx, error, &OnceSite { subsystem, id, err_kind });
}
