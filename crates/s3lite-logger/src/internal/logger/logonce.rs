//! PORT OF go-src/internal/logger/logonce.go (158 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::sync::LazyLock;

// LogOnce provides the function type for logger.LogOnceIf() function
pub type LogOnce = Arc<dyn Fn(&Ctx, Option<&Error>, &str, &[&str]) + Send + Sync>;

// NOTE(port): Err is kept as the message of the (unwrapped) error: anyhow::Error is not Clone.
#[derive(Debug, Clone, Default)]
pub struct OnceErr {
    pub err: String,
    pub count: i64,
}

// Holds a map of recently logged errors.
pub struct LogOnceType {
    pub id_map: parking_lot::Mutex<HashMap<String, OnceErr>>,
}

// Where an error is reported from: the subsystem, the identifier of the related log messages and the error kinds.
pub(crate) struct OnceSite<'a> {
    pub subsystem: &'a str,
    pub id: &'a str,
    pub err_kind: &'a [&'a str],
}

impl LogOnceType {
    pub(crate) fn log_once_console_if(&self, ctx: &Ctx, err: Option<&Error>, site: &OnceSite<'_>) {
        if let Some(err) = err
            && self.is_new_error(err, site.id)
        {
            console_log_if(ctx, site.subsystem, Some(err), site.err_kind);
        }
    }

    // One log message per error.
    pub(crate) fn log_once_if(&self, ctx: &Ctx, err: Option<&Error>, site: &OnceSite<'_>) {
        if let Some(err) = err
            && self.is_new_error(err, site.id)
        {
            log_if_error(ctx, site.subsystem, Some(err), site.err_kind);
        }
    }

    // isNewError records `err` under `id`; false when the same error was recorded for `id` before (it is counted).
    fn is_new_error(&self, err: &Error, id: &str) -> bool {
        let nerr = unwrap_errs(err);
        let mut id_map = self.id_map.lock();
        let Some(previous) = id_map.get_mut(id) else {
            id_map.insert(id.to_string(), OnceErr { err: nerr, count: 1 });
            return true;
        };
        if previous.err != nerr {
            return true;
        }
        // if errors are equal do not log.
        previous.count += 1;
        false
    }

    // Cleanup the map every one hour so that the log message is printed again for the user to notice.
    pub(crate) fn cleanup_routine(&self) {
        loop {
            std::thread::sleep(Duration::from_hours(1));

            let mut id_map = self.id_map.lock();
            *id_map = HashMap::new();
        }
    }
}

pub const UNWRAP_ERRS_DEPTH: i32 = 3;

// unwrapErrs upto the point where errors.Unwrap(err) returns nil
// (returns the message of the leaf error, see onceErr)
pub fn unwrap_errs(err: &Error) -> String {
    let chain: Vec<String> = err.chain().map(std::string::ToString::to_string).collect();
    let mut leaf_err: String = String::new();
    // uerr := errors.Unwrap(err)
    let mut index = 1usize;
    let mut uerr: Option<&String> = chain.get(index);
    let mut depth = 1;
    while let Some(current) = uerr {
        // Save the current `uerr`
        leaf_err = current.clone();
        // continue to look for leaf errors underneath
        index += 1;
        uerr = chain.get(index);
        depth += 1;
        if depth == UNWRAP_ERRS_DEPTH {
            // If we have reached enough depth we
            // do not further recurse down, this
            // is done to avoid any unnecessary
            // latencies this might bring.
            break;
        }
    }
    if uerr.is_none() {
        leaf_err = err.to_string();
    }
    leaf_err
}

// Returns logOnceType
pub(crate) fn new_log_once_type() -> Arc<LogOnceType> {
    let once = Arc::new(LogOnceType { id_map: parking_lot::Mutex::new(HashMap::new()) });
    let l2 = once.clone();
    std::thread::spawn(move || l2.cleanup_routine()); // go l.cleanupRoutine()
    once
}

pub static LOG_ONCE: LazyLock<Arc<LogOnceType>> = LazyLock::new(new_log_once_type);

// LogOnceIf - Logs notification errors - once per error.
// id is a unique identifier for related log messages, refer to cmd/notification.go
// on how it is used.
pub fn log_once_if(ctx: &Ctx, subsystem: &str, error: impl AsLogErr, id: &str, err_kind: &[&str]) {
    let error = error.as_log_err();
    if log_ignore_error(error) {
        return;
    }
    LOG_ONCE.log_once_if(ctx, error, &OnceSite { subsystem, id, err_kind });
}

// LogOnceConsoleIf - similar to LogOnceIf but exclusively only logs to console target.
pub fn log_once_console_if(ctx: &Ctx, subsystem: &str, error: impl AsLogErr, id: &str, err_kind: &[&str]) {
    let error = error.as_log_err();
    if log_ignore_error(error) {
        return;
    }
    LOG_ONCE.log_once_console_if(ctx, error, &OnceSite { subsystem, id, err_kind });
}
