//! PORT OF go-src/internal/logger/logonce.go (158 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::sync::LazyLock;

// LogOnce provides the function type for logger.LogOnceIf() function
pub type LogOnce = Arc<dyn Fn(&Ctx, Option<&Error>, &str, &[&str]) + Send + Sync>;

// NOTE(port): Err is kept as the message of the (unwrapped) error: anyhow::Error is not Clone.
#[derive(Debug, Clone, Default)]
pub struct onceErr {
    pub Err: String,
    pub Count: i64,
}

// Holds a map of recently logged errors.
pub struct logOnceType {
    pub IDMap: parking_lot::Mutex<HashMap<String, onceErr>>,
}

// Where an error is reported from: the subsystem, the identifier of the related log messages and the error kinds.
pub(crate) struct OnceSite<'a> {
    pub subsystem: &'a str,
    pub id: &'a str,
    pub errKind: &'a [&'a str],
}

impl logOnceType {
    pub(crate) fn logOnceConsoleIf(&self, ctx: &Ctx, err: Option<&Error>, site: &OnceSite<'_>) {
        if let Some(err) = err
            && self.isNewError(err, site.id)
        {
            consoleLogIf(ctx, site.subsystem, Some(err), site.errKind);
        }
    }

    // One log message per error.
    pub(crate) fn logOnceIf(&self, ctx: &Ctx, err: Option<&Error>, site: &OnceSite<'_>) {
        if let Some(err) = err
            && self.isNewError(err, site.id)
        {
            logIf(ctx, site.subsystem, Some(err), site.errKind);
        }
    }

    // isNewError records `err` under `id`; false when the same error was recorded for `id` before (it is counted).
    fn isNewError(&self, err: &Error, id: &str) -> bool {
        let nerr = unwrapErrs(err);
        let mut idMap = self.IDMap.lock();
        let Some(prev) = idMap.get_mut(id) else {
            idMap.insert(id.to_string(), onceErr { Err: nerr, Count: 1 });
            return true;
        };
        if prev.Err != nerr {
            return true;
        }
        // if errors are equal do not log.
        prev.Count += 1;
        false
    }

    // Cleanup the map every one hour so that the log message is printed again for the user to notice.
    pub(crate) fn cleanupRoutine(&self) {
        loop {
            std::thread::sleep(Duration::from_hours(1));

            let mut idMap = self.IDMap.lock();
            *idMap = HashMap::new();
        }
    }
}

pub const unwrapErrsDepth: i32 = 3;

// unwrapErrs upto the point where errors.Unwrap(err) returns nil
// (returns the message of the leaf error, see onceErr)
pub fn unwrapErrs(err: &Error) -> String {
    let chain: Vec<String> = err.chain().map(std::string::ToString::to_string).collect();
    let mut leafErr: String = String::new();
    // uerr := errors.Unwrap(err)
    let mut idx = 1usize;
    let mut uerr: Option<&String> = chain.get(idx);
    let mut depth = 1;
    while let Some(u) = uerr {
        // Save the current `uerr`
        leafErr = u.clone();
        // continue to look for leaf errors underneath
        idx += 1;
        uerr = chain.get(idx);
        depth += 1;
        if depth == unwrapErrsDepth {
            // If we have reached enough depth we
            // do not further recurse down, this
            // is done to avoid any unnecessary
            // latencies this might bring.
            break;
        }
    }
    if uerr.is_none() {
        leafErr = err.to_string();
    }
    leafErr
}

// Returns logOnceType
pub(crate) fn newLogOnceType() -> Arc<logOnceType> {
    let l = Arc::new(logOnceType { IDMap: parking_lot::Mutex::new(HashMap::new()) });
    let l2 = l.clone();
    std::thread::spawn(move || l2.cleanupRoutine()); // go l.cleanupRoutine()
    l
}

pub static logOnce: LazyLock<Arc<logOnceType>> = LazyLock::new(newLogOnceType);

// LogOnceIf - Logs notification errors - once per error.
// id is a unique identifier for related log messages, refer to cmd/notification.go
// on how it is used.
pub fn LogOnceIf(ctx: &Ctx, subsystem: &str, err: impl AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    if logIgnoreError(err) {
        return;
    }
    logOnce.logOnceIf(ctx, err, &OnceSite { subsystem, id, errKind });
}

// LogOnceConsoleIf - similar to LogOnceIf but exclusively only logs to console target.
pub fn LogOnceConsoleIf(ctx: &Ctx, subsystem: &str, err: impl AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    if logIgnoreError(err) {
        return;
    }
    logOnce.logOnceConsoleIf(ctx, err, &OnceSite { subsystem, id, errKind });
}
