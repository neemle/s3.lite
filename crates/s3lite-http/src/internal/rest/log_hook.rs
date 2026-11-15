//! Rust-only: the logging seam of the REST client. The logger sits above this crate in the dependency graph, so the
//! client reports through two sinks that the root installs at start-up (`bootstrap::init_all`); without a sink the
//! messages go to stderr.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]
use crate::prelude::*;
use crate::vendor::context::Context;
use std::fmt::Display;

/// `logger::LogOnceIf(ctx, subsystem, err, id, &[])`: reports `err` once per `id`.
pub type LogOnceFn = fn(ctx: &Context, subsystem: &str, err: &Error, id: &str);

/// `logger::Event(ctx, subsystem, msg, args)`: an informational line, `%s` placeholders filled from `args`.
pub type LogEventFn = fn(ctx: &Context, subsystem: &str, msg: &str, args: &[&dyn Display]);

static LOG_ONCE_HOOK: std::sync::OnceLock<LogOnceFn> = std::sync::OnceLock::new();
static LOG_EVENT_HOOK: std::sync::OnceLock<LogEventFn> = std::sync::OnceLock::new();

/// Installs the "log once" sink; the first call wins and later calls return false.
pub fn SetLogOnceHook(f: LogOnceFn) -> bool {
    LOG_ONCE_HOOK.set(f).is_ok()
}

/// Installs the event sink; the first call wins and later calls return false.
pub fn SetLogEventHook(f: LogEventFn) -> bool {
    LOG_EVENT_HOOK.set(f).is_ok()
}

/// Reports `err` once per `id` through the installed sink.
pub fn restLogOnceIf(ctx: &Context, subsystem: &str, err: &Error, id: &str) {
    match LOG_ONCE_HOOK.get() {
        Some(sink) => sink(ctx, subsystem, err, id),
        None => eprintln!("{subsystem}: {id}: {err}"),
    }
}

/// Reports an informational line through the installed sink.
pub fn restLogEvent(ctx: &Context, subsystem: &str, msg: &str, args: &[&dyn Display]) {
    match LOG_EVENT_HOOK.get() {
        Some(sink) => sink(ctx, subsystem, msg, args),
        None => eprintln!("{subsystem}: {}", fillPlaceholders(msg, args)),
    }
}

// fillPlaceholders replaces each `%s` of `msg` by the next argument; surplus placeholders stay as written.
fn fillPlaceholders(msg: &str, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(msg.len());
    let mut args = args.iter();
    let mut rest = msg;
    while let Some(i) = rest.find("%s") {
        out.push_str(&rest[..i]);
        match args.next() {
            Some(a) => out.push_str(&a.to_string()),
            None => out.push_str("%s"),
        }
        rest = &rest[i + 2..];
    }
    out.push_str(rest);
    out
}
