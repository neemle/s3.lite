//! PORT OF go-src/internal/logger/logonce.go (158 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use once_cell::sync::Lazy;

// LogOnce provides the function type for logger.LogOnceIf() function
pub type LogOnce = Arc<dyn Fn(&Context, Option<&Error>, &str, &[&str]) + Send + Sync>;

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

impl logOnceType {
    pub fn logOnceConsoleIf(&self, ctx: &Context, subsystem: &str, err: Option<&Error>, id: &str, errKind: &[&str]) {
        let err = match err {
            None => return,
            Some(e) => e,
        };

        let nerr = unwrapErrs(err);
        let mut shouldLog = true;
        {
            let mut idMap = self.IDMap.lock();
            match idMap.get(id).cloned() {
                None => {
                    idMap.insert(id.to_string(), onceErr { Err: nerr.clone(), Count: 1 });
                }
                Some(mut prev) => {
                    if prev.Err == nerr {
                        // if errors are equal do not log.
                        prev.Count += 1;
                        idMap.insert(id.to_string(), prev);
                        shouldLog = false;
                    }
                }
            }
        }

        if shouldLog {
            consoleLogIf(ctx, subsystem, Some(err), errKind);
        }
    }

    // One log message per error.
    pub fn logOnceIf(&self, ctx: &Context, subsystem: &str, err: Option<&Error>, id: &str, errKind: &[&str]) {
        let err = match err {
            None => return,
            Some(e) => e,
        };

        let nerr = unwrapErrs(err);
        let mut shouldLog = true;
        {
            let mut idMap = self.IDMap.lock();
            match idMap.get(id).cloned() {
                None => {
                    idMap.insert(id.to_string(), onceErr { Err: nerr.clone(), Count: 1 });
                }
                Some(mut prev) => {
                    if prev.Err == nerr {
                        // if errors are equal do not log.
                        prev.Count += 1;
                        idMap.insert(id.to_string(), prev);
                        shouldLog = false;
                    }
                }
            }
        }

        if shouldLog {
            logIf(ctx, subsystem, Some(err), errKind);
        }
    }

    // Cleanup the map every one hour so that the log message is printed again for the user to notice.
    pub fn cleanupRoutine(&self) {
        loop {
            std::thread::sleep(Duration::from_secs(3600));

            let mut idMap = self.IDMap.lock();
            *idMap = HashMap::new();
        }
    }
}

pub const unwrapErrsDepth: i32 = 3;

// unwrapErrs upto the point where errors.Unwrap(err) returns nil
// (returns the message of the leaf error, see onceErr)
pub fn unwrapErrs(err: &Error) -> String {
    let chain: Vec<String> = err.chain().map(|c| c.to_string()).collect();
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
pub fn newLogOnceType() -> Arc<logOnceType> {
    let l = Arc::new(logOnceType { IDMap: parking_lot::Mutex::new(HashMap::new()) });
    let l2 = l.clone();
    std::thread::spawn(move || l2.cleanupRoutine()); // go l.cleanupRoutine()
    l
}

pub static logOnce: Lazy<Arc<logOnceType>> = Lazy::new(newLogOnceType);

// LogOnceIf - Logs notification errors - once per error.
// id is a unique identifier for related log messages, refer to cmd/notification.go
// on how it is used.
pub fn LogOnceIf(ctx: &Context, subsystem: &str, err: impl AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    if logIgnoreError(err) {
        return;
    }
    logOnce.logOnceIf(ctx, subsystem, err, id, errKind);
}

// LogOnceConsoleIf - similar to LogOnceIf but exclusively only logs to console target.
pub fn LogOnceConsoleIf(ctx: &Context, subsystem: &str, err: impl AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    if logIgnoreError(err) {
        return;
    }
    logOnce.logOnceConsoleIf(ctx, subsystem, err, id, errKind);
}
