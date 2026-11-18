//! PORT OF go-src/internal/logger/console.go (324 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;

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
pub(crate) fn fprint(text: &str) {
    let _ = OUTPUT.lock().write_all(text.as_bytes());
}

pub(crate) fn fprintln(text: &str) {
    let mut output = OUTPUT.lock();
    let _ = output.write_all(text.as_bytes());
    let _ = output.write_all(b"\n");
}

// Logger interface describes the methods that need to be implemented to satisfy the interface requirements.
pub trait Logger {
    fn json(&self, message: &str, args: &[&dyn std::fmt::Display]);
    fn quiet(&self, message: &str, args: &[&dyn std::fmt::Display]);
    fn pretty(&self, message: &str, args: &[&dyn std::fmt::Display]);
}

pub fn console_log(console: &dyn Logger, message: &str, args: &[&dyn std::fmt::Display]) {
    if JSON_FLAG.load(Ordering::SeqCst) {
        // Strip escape control characters from json message
        let message = ANSI_RE.replace_all(message, regex::NoExpand("")).to_string();
        console.json(&message, args);
    } else if QUIET_FLAG.load(Ordering::SeqCst) {
        let mut args: Vec<&dyn std::fmt::Display> = args.to_vec();
        let mut message: &str = message;
        let orig: &str = message;
        if !message.is_empty() && args.is_empty() {
            args.push(&orig);
            message = "%s";
        }
        console.quiet(&(message.to_string() + "\n"), &args);
    } else {
        let mut args: Vec<&dyn std::fmt::Display> = args.to_vec();
        let mut message: &str = message;
        let orig: &str = message;
        if !message.is_empty() && args.is_empty() {
            args.push(&orig);
            message = "%s";
        }
        console.pretty(&(message.to_string() + "\n"), &args);
    }
}

// Fatal prints only fatal error message with no stack trace
// it will be called for input validation failures
pub fn log_fatal(error: impl AsLogErr, message: impl AsRef<str>, data: &[&dyn std::fmt::Display]) {
    let message: &str = message.as_ref();
    let none;
    let error = match error.as_log_err() {
        Some(log_error) => log_error,
        None => {
            none = anyhow::anyhow!("a fatal error");
            &none
        }
    };
    fatal(error, message, data);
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
    let f = ERROR_FMT_FUNC.read().clone();
    console_log(&FATAL_MESSAGE, &f(&message, err, JSON_FLAG.load(Ordering::SeqCst)), &[]);
}

pub(crate) static FATAL_MESSAGE: FatalMsg = FatalMsg;

pub(crate) struct FatalMsg;

impl Logger for FatalMsg {
    fn json(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        let message: String;
        if msg != "" {
            message = fmt_sprintf(msg, args);
        } else {
            message = fmt_sprint(args);
        }
        let log_json = serde_json::to_string(&log::Entry {
            level: FATAL_KIND.to_string(),
            message: message.clone(),
            time: Timestamp::now(),
            trace: Some(log::Trace {
                message: message,
                source: vec![get_source(6)],
                ..Default::default()
            }),
            ..Default::default()
        });
        let log_json = match log_json {
            Ok(j) => j,
            Err(error) => panic!("{}", error),
        };
        fprintln(&log_json);
        exit_process(1);
    }

    fn quiet(&self, message: &str, args: &[&dyn std::fmt::Display]) {
        self.pretty(message, args);
    }

    fn pretty(&self, message: &str, args: &[&dyn std::fmt::Display]) {
        // Build the passed error message
        let err_msg = fmt_sprintf(message, args);

        let mut tag_printed = false;

        // Print the error message: the following code takes care
        // of splitting error text and always pretty printing the
        // red banner along with the error message. Since the error
        // message itself contains some colored text, we needed
        // to use some ANSI control escapes to cursor color state
        // and freely move in the screen.
        for line in err_msg.split('\n') {
            if line.is_empty() {
                // No more text to print, just quit.
                break;
            }

            // Save the attributes of the current cursor helps
            // us save the text color of the passed error message
            ansi_save_attributes();
            // Print banner with or without the log tag
            if !tag_printed {
                fprint(&LOG_BANNER);
                tag_printed = true;
            } else {
                fprint(&EMPTY_BANNER);
            }
            // Restore the text color of the error message
            ansi_restore_attributes();
            ansi_move_right(BANNER_WIDTH);
            // Continue  error message printing
            fprintln(line);
        }

        // Exit because this is a fatal error message
        exit_process(1);
    }
}

pub(crate) const LOG_TAG: &str = "FATAL";
pub(crate) static LOG_BANNER: LazyLock<String> = LazyLock::new(|| color::bg_red(&color::fg_white(&color::bold(LOG_TAG))) + " ");
pub(crate) static EMPTY_BANNER: LazyLock<String> = LazyLock::new(|| color::bg_red(&LOG_TAG.chars().map(|_| ' ').collect::<String>()) + " ");
pub(crate) const BANNER_WIDTH: usize = LOG_TAG.len() + 1;

pub(crate) struct InfoMsg;

pub(crate) static INFO: InfoMsg = InfoMsg;

impl Logger for InfoMsg {
    fn json(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        let message: String;
        if msg != "" {
            message = fmt_sprintf(msg, args);
        } else {
            message = fmt_sprint(args);
        }
        let log_json = serde_json::to_string(&log::Entry {
            level: INFO_KIND.to_string(),
            message: message,
            time: Timestamp::now(),
            ..Default::default()
        });
        let log_json = match log_json {
            Ok(j) => j,
            Err(error) => panic!("{}", error),
        };
        fprintln(&log_json);
    }

    fn quiet(&self, _msg: &str, _args: &[&dyn std::fmt::Display]) {}

    fn pretty(&self, message: &str, args: &[&dyn std::fmt::Display]) {
        if message == "" {
            fprintln(&args.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(" "));
        } else {
            fprint(&fmt_sprintf(&("INFO: ".to_string() + message), args));
        }
    }
}

pub struct ErrorMsg;

pub static ERROR_MESSAGE: ErrorMsg = ErrorMsg;

impl Logger for ErrorMsg {
    fn json(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        let message: String;
        if msg != "" {
            message = fmt_sprintf(msg, args);
        } else {
            message = fmt_sprint(args);
        }
        let log_json = serde_json::to_string(&log::Entry {
            level: ERROR_KIND.to_string(),
            message: message.clone(),
            time: Timestamp::now(),
            trace: Some(log::Trace {
                message: message,
                source: vec![get_source(6)],
                ..Default::default()
            }),
            ..Default::default()
        });
        let log_json = match log_json {
            Ok(j) => j,
            Err(error) => panic!("{}", error),
        };
        fprintln(&log_json);
    }

    fn quiet(&self, message: &str, args: &[&dyn std::fmt::Display]) {
        self.pretty(message, args);
    }

    fn pretty(&self, message: &str, args: &[&dyn std::fmt::Display]) {
        if message == "" {
            fprintln(&args.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(" "));
        } else {
            fprint(&fmt_sprintf(&("ERRO: ".to_string() + message), args));
        }
    }
}

// Error :
pub fn error(message: &str, data: &[&dyn std::fmt::Display]) {
    if DISABLE_LOG.load(Ordering::SeqCst) {
        return;
    }
    console_log(&ERROR_MESSAGE, message, data);
}

// Info :
pub fn info(message: &str, data: &[&dyn std::fmt::Display]) {
    if DISABLE_LOG.load(Ordering::SeqCst) {
        return;
    }
    console_log(&INFO, message, data);
}

// Startup :
pub fn startup(message: &str, data: &[&dyn std::fmt::Display]) {
    if DISABLE_LOG.load(Ordering::SeqCst) {
        return;
    }
    console_log(&STARTUP, message, data);
}

pub(crate) struct StartupMsg;

pub(crate) static STARTUP: StartupMsg = StartupMsg;

impl Logger for StartupMsg {
    fn json(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        let message: String;
        if msg != "" {
            message = fmt_sprintf(msg, args);
        } else {
            message = fmt_sprint(args);
        }
        let log_json = serde_json::to_string(&log::Entry {
            level: INFO_KIND.to_string(),
            message: message,
            time: Timestamp::now(),
            ..Default::default()
        });
        let log_json = match log_json {
            Ok(j) => j,
            Err(error) => panic!("{}", error),
        };
        fprintln(&log_json);
    }

    fn quiet(&self, _msg: &str, _args: &[&dyn std::fmt::Display]) {}

    fn pretty(&self, message: &str, args: &[&dyn std::fmt::Display]) {
        if message == "" {
            fprintln(&args.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(" "));
        } else {
            fprint(&fmt_sprintf(message, args));
        }
    }
}

pub(crate) struct WarningMsg;

pub(crate) static WARNING_MESSAGE: WarningMsg = WarningMsg;

impl Logger for WarningMsg {
    fn json(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        let message: String;
        if msg != "" {
            message = fmt_sprintf(msg, args);
        } else {
            message = fmt_sprint(args);
        }
        let log_json = serde_json::to_string(&log::Entry {
            level: WARNING_KIND.to_string(),
            message: message.clone(),
            time: Timestamp::now(),
            trace: Some(log::Trace {
                message: message,
                source: vec![get_source(6)],
                ..Default::default()
            }),
            ..Default::default()
        });
        let log_json = match log_json {
            Ok(j) => j,
            Err(error) => panic!("{}", error),
        };
        fprintln(&log_json);
    }

    fn quiet(&self, message: &str, args: &[&dyn std::fmt::Display]) {
        self.pretty(message, args);
    }

    fn pretty(&self, message: &str, args: &[&dyn std::fmt::Display]) {
        if message == "" {
            fprintln(&args.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(" "));
        } else {
            fprint(&fmt_sprintf(&("WARN: ".to_string() + message), args));
        }
    }
}

// Warning :
pub fn warning(message: &str, data: &[&dyn std::fmt::Display]) {
    if DISABLE_LOG.load(Ordering::SeqCst) {
        return;
    }
    console_log(&WARNING_MESSAGE, message, data);
}
