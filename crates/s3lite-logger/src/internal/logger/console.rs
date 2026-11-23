//! PORT OF go-src/internal/logger/console.go (324 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::internal::logger::message;
use crate::internal::logger::logger::{
    DISABLE_LOG, ERROR_FMT_FUNC, ERROR_KIND, FATAL_KIND, INFO_KIND, JSON_FLAG, OUTPUT, QUIET_FLAG,
    WARNING_KIND,
};
use crate::internal::logger::stack_trace::StackTrace;
use crate::internal::logger::utils::{AsLogErr, BannerEscapes, fmt_sprint, fmt_sprintf};
use base64::Engine as _;
use crate::internal::logger::reqinfo::ReqInfoPtr as _;
use crate::internal::store::Store as _;
use anyhow::anyhow;
use crate::prelude::Error;
use std::sync::Arc;

use std::io::Write;
use std::sync::atomic::Ordering;

use std::sync::LazyLock;

use crate::admin_types::logger::log;
use crate::internal::color;

// ConsoleLoggerTgt is a stringified value to represent console logging
pub const CONSOLE_LOGGER_TGT: &str = "console+http";

// ExitFunc is called by Fatal() class functions, by default it calls os.Exit()
pub static EXIT_FUNC: LazyLock<parking_lot::RwLock<Arc<dyn Fn(i32) + Send + Sync>>> =
    LazyLock::new(|| parking_lot::RwLock::new(Arc::new(|code: i32| std::process::exit(code))));

// exitProcess calls ExitFunc without holding its lock (an exit callback may replace it).
fn exit_process(code: i32) {
    let exit = EXIT_FUNC.read().clone();
    exit(code);
}

// fmt.Fprint(Output, ...) / fmt.Fprintln(Output, ...) helpers
fn fprint(text: &str) {
    let _ = OUTPUT.lock().write_all(text.as_bytes());
}

fn fprintln(text: &str) {
    let mut output = OUTPUT.lock();
    let _ = output.write_all(text.as_bytes());
    let _ = output.write_all(b"\n");
}

/// The frame of the stack that the JSON entries name as their source: the caller of the console function.
const JSON_SOURCE_LEVEL: usize = 6;

/// What a console function prints: the kind decides the level of the JSON entry, the prefix of the pretty line and
/// whether quiet mode still shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConsoleKind {
    Fatal,
    Error,
    Warning,
    Info,
    Startup,
}

impl ConsoleKind {
    fn json_level(self) -> &'static str {
        match self {
            ConsoleKind::Fatal => FATAL_KIND,
            ConsoleKind::Error => ERROR_KIND,
            ConsoleKind::Warning => WARNING_KIND,
            ConsoleKind::Info | ConsoleKind::Startup => INFO_KIND,
        }
    }

    // Fatal, error and warning entries name the place that logged them.
    fn names_source(self) -> bool {
        matches!(self, ConsoleKind::Fatal | ConsoleKind::Error | ConsoleKind::Warning)
    }

    fn prefix(self) -> &'static str {
        match self {
            ConsoleKind::Error => "ERRO: ",
            ConsoleKind::Warning => "WARN: ",
            ConsoleKind::Info => "INFO: ",
            ConsoleKind::Fatal | ConsoleKind::Startup => "",
        }
    }

    // Quiet mode hides the informational kinds.
    fn quiet_hides(self) -> bool {
        matches!(self, ConsoleKind::Info | ConsoleKind::Startup)
    }

    fn print_json(self, message: &str, args: &[&dyn std::fmt::Display]) {
        let message = if message == "" { fmt_sprint(args) } else { fmt_sprintf(message, args) };
        let trace = self
            .names_source()
            .then(|| log::Trace { message: message.clone(), source: vec![StackTrace::capture().source(JSON_SOURCE_LEVEL)], ..Default::default() });
        let entry = log::Entry { level: self.json_level().to_string(), message, time: Timestamp::now(), trace, ..Default::default() };
        // an entry of strings and numbers always serializes
        fprintln(&serde_json::to_string(&entry).unwrap_or_default());
        if self == ConsoleKind::Fatal {
            exit_process(1);
        }
    }

    fn print_pretty(self, message: &str, args: &[&dyn std::fmt::Display]) {
        if self == ConsoleKind::Fatal {
            Self::print_fatal_banner(&fmt_sprintf(message, args));
        } else {
            fprint(&fmt_sprintf(&(self.prefix().to_string() + message), args));
        }
    }

    // Prints the error message line by line behind the red banner (the first line carries the FATAL tag), then exits.
    // The escapes take care of the colored text of the message: they save and restore the cursor attributes.
    fn print_fatal_banner(error_message: &str) {
        let escapes = BannerEscapes::new(color::is_terminal());
        let mut stdout = std::io::stdout();
        let mut tag_printed = false;
        for line in error_message.split('\n') {
            if line.is_empty() {
                // No more text to print, just quit.
                break;
            }
            let _ = escapes.save_attributes(&mut stdout);
            fprint(if tag_printed { &EMPTY_BANNER } else { &LOG_BANNER });
            tag_printed = true;
            let _ = escapes.restore_attributes(&mut stdout);
            let _ = escapes.move_right(&mut stdout, BANNER_WIDTH);
            fprintln(line);
        }

        // Exit because this is a fatal error message
        exit_process(1);
    }

    fn print(self, message: &str, args: &[&dyn std::fmt::Display]) {
        if JSON_FLAG.load(Ordering::SeqCst) {
            // Strip escape control characters from json message
            self.print_json(&strip_ansi(message), args);
        } else if QUIET_FLAG.load(Ordering::SeqCst) && self.quiet_hides() {
            // nothing: quiet mode shows only errors and warnings
        } else {
            // a message without arguments is printed verbatim: it may contain `%`
            let (message, args): (&str, Vec<&dyn std::fmt::Display>) =
                if message.is_empty() || !args.is_empty() { (message, args.to_vec()) } else { ("%s", vec![&message]) };
            self.print_pretty(&(message.to_string() + "\n"), &args);
        }
    }
}

// The text without its ANSI color sequences (`ESC [ ... m`).
fn strip_ansi(text: &str) -> String {
    let mut stripped = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('\x1b') {
        let Some(length) = rest[start..].find('m') else { break };
        stripped.push_str(&rest[..start]);
        rest = &rest[start + length + 1..];
    }
    stripped.push_str(rest);
    stripped
}

// Fatal prints only fatal error message with no stack trace
// it will be called for input validation failures
pub fn log_fatal(error: impl AsLogErr, message: impl AsRef<str>, data: &[&dyn std::fmt::Display]) {
    log_fatal_option(error.as_log_err(), message.as_ref(), data);
}

fn log_fatal_option(error: Option<&Error>, message: &str, data: &[&dyn std::fmt::Display]) {
    match error {
        Some(log_error) => fatal(log_error, message, data),
        None => fatal(&anyhow::anyhow!("a fatal error"), message, data),
    }
}

pub fn fatal(err: &Error, message: &str, data: &[&dyn std::fmt::Display]) {
    let message: String = if message == "" {
        if !data.is_empty() {
            fmt_sprint(data)
        } else {
            "a fatal error".to_string()
        }
    } else {
        fmt_sprintf(message, data)
    };
    let render = ERROR_FMT_FUNC.read().clone();
    ConsoleKind::Fatal.print(&render(&message, err, JSON_FLAG.load(Ordering::SeqCst)), &[]);
}

const LOG_TAG: &str = "FATAL";
static LOG_BANNER: LazyLock<String> = LazyLock::new(|| color::bg_red(&color::fg_white(&color::bold(LOG_TAG))) + " ");
static EMPTY_BANNER: LazyLock<String> = LazyLock::new(|| color::bg_red(&LOG_TAG.chars().map(|_| ' ').collect::<String>()) + " ");
const BANNER_WIDTH: usize = LOG_TAG.len() + 1;

// Error :
pub fn error(message: &str, data: &[&dyn std::fmt::Display]) {
    if !DISABLE_LOG.load(Ordering::SeqCst) {
        ConsoleKind::Error.print(message, data);
    }
}

// Info :
pub fn info(message: &str, data: &[&dyn std::fmt::Display]) {
    if !DISABLE_LOG.load(Ordering::SeqCst) {
        ConsoleKind::Info.print(message, data);
    }
}

// Startup :
pub fn startup(message: &str, data: &[&dyn std::fmt::Display]) {
    if !DISABLE_LOG.load(Ordering::SeqCst) {
        ConsoleKind::Startup.print(message, data);
    }
}

// Warning :
pub fn warning(message: &str, data: &[&dyn std::fmt::Display]) {
    if !DISABLE_LOG.load(Ordering::SeqCst) {
        ConsoleKind::Warning.print(message, data);
    }
}
