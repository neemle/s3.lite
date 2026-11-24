//! Rust-only: the logging seam of the REST client. The logger sits above this crate in the dependency graph, so the
//! client reports through two sinks that the root installs at start-up (`bootstrap::init_all`); without a sink the
//! messages go to stderr.
#![warn(unused_must_use)]
#![warn(unused_must_use)]
use crate::prelude::Error;
use s3lite_ctx::Ctx;
use std::fmt::Display;

/// `logger::LogOnceIf(ctx, subsystem, err, id, &[])`: reports `err` once per `id`.
pub(crate) type LogOnceFn = fn(ctx: &Ctx, subsystem: &str, err: &Error, id: &str);

/// `logger::Event(ctx, subsystem, msg, args)`: an informational line, `%s` placeholders filled from `args`.
pub(crate) type LogEventFn = fn(ctx: &Ctx, subsystem: &str, msg: &str, args: &[&dyn Display]);

static LOG_ONCE_HOOK: std::sync::OnceLock<LogOnceFn> = std::sync::OnceLock::new();
static LOG_EVENT_HOOK: std::sync::OnceLock<LogEventFn> = std::sync::OnceLock::new();

/// Installs the "log once" sink; the first call wins and later calls return false.
pub fn set_log_once_hook(f: LogOnceFn) -> bool {
    LOG_ONCE_HOOK.set(f).is_ok()
}

/// Installs the event sink; the first call wins and later calls return false.
pub fn set_log_event_hook(f: LogEventFn) -> bool {
    LOG_EVENT_HOOK.set(f).is_ok()
}

/// Reports `err` once per `id` through the installed sink.
pub fn rest_log_once_if(ctx: &Ctx, subsystem: &str, err: &Error, id: &str) {
    match LOG_ONCE_HOOK.get() {
        Some(sink) => sink(ctx, subsystem, err, id),
        None => eprintln!("{subsystem}: {id}: {err}"),
    }
}

/// Reports an informational line through the installed sink.
pub fn rest_log_event(ctx: &Ctx, subsystem: &str, message: &str, args: &[&dyn Display]) {
    match LOG_EVENT_HOOK.get() {
        Some(sink) => sink(ctx, subsystem, message, args),
        None => eprintln!("{subsystem}: {}", fill_placeholders(message, args)),
    }
}

// fillPlaceholders replaces each `%s` of `msg` by the next argument; surplus placeholders stay as written.
fn fill_placeholders(message: &str, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(message.len());
    let mut args = args.iter();
    let mut rest = message;
    while let Some(i) = rest.find("%s") {
        out.push_str(&rest[..i]);
        match args.next() {
            Some(argument) => out.push_str(&argument.to_string()),
            None => out.push_str("%s"),
        }
        rest = &rest[i + 2..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
#[path = "log_hook_tests.rs"]
mod tests;
