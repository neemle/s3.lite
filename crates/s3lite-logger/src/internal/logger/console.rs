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
pub(crate) fn fprint(s: &str) {
    let _ = OUTPUT.lock().write_all(s.as_bytes());
}

pub(crate) fn fprintln(s: &str) {
    let mut o = OUTPUT.lock();
    let _ = o.write_all(s.as_bytes());
    let _ = o.write_all(b"\n");
}

// Logger interface describes the methods that need to be implemented to satisfy the interface requirements.
pub trait Logger {
    fn json(&self, msg: &str, args: &[&dyn std::fmt::Display]);
    fn quiet(&self, msg: &str, args: &[&dyn std::fmt::Display]);
    fn pretty(&self, msg: &str, args: &[&dyn std::fmt::Display]);
}

pub fn console_log(console: &dyn Logger, msg: &str, args: &[&dyn std::fmt::Display]) {
    if JSON_FLAG.load(Ordering::SeqCst) {
        // Strip escape control characters from json message
        let msg = ANSI_RE.replace_all(msg, regex::NoExpand("")).to_string();
        console.json(&msg, args);
    } else if QUIET_FLAG.load(Ordering::SeqCst) {
        let mut args: Vec<&dyn std::fmt::Display> = args.to_vec();
        let mut msg: &str = msg;
        let orig: &str = msg;
        if !msg.is_empty() && args.is_empty() {
            args.push(&orig);
            msg = "%s";
        }
        console.quiet(&(msg.to_string() + "\n"), &args);
    } else {
        let mut args: Vec<&dyn std::fmt::Display> = args.to_vec();
        let mut msg: &str = msg;
        let orig: &str = msg;
        if !msg.is_empty() && args.is_empty() {
            args.push(&orig);
            msg = "%s";
        }
        console.pretty(&(msg.to_string() + "\n"), &args);
    }
}

// Fatal prints only fatal error message with no stack trace
// it will be called for input validation failures
pub fn log_fatal(err: impl AsLogErr, msg: impl AsRef<str>, data: &[&dyn std::fmt::Display]) {
    let msg: &str = msg.as_ref();
    let none;
    let err = match err.as_log_err() {
        Some(e) => e,
        None => {
            none = anyhow::anyhow!("a fatal error");
            &none
        }
    };
    fatal(err, msg, data);
}

pub fn fatal(err: &Error, msg: &str, data: &[&dyn std::fmt::Display]) {
    let msg: String = if msg == "" {
        if !data.is_empty() {
            fmt_sprint(data)
        } else {
            "a fatal error".to_string()
        }
    } else {
        fmt_sprintf(msg, data)
    };
    let f = ERROR_FMT_FUNC.read().clone();
    console_log(&FATAL_MESSAGE, &f(&msg, err, JSON_FLAG.load(Ordering::SeqCst)), &[]);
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
            Err(err) => panic!("{}", err),
        };
        fprintln(&log_json);
        exit_process(1);
    }

    fn quiet(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        self.pretty(msg, args);
    }

    fn pretty(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        // Build the passed error message
        let err_msg = fmt_sprintf(msg, args);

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
            Err(err) => panic!("{}", err),
        };
        fprintln(&log_json);
    }

    fn quiet(&self, _msg: &str, _args: &[&dyn std::fmt::Display]) {}

    fn pretty(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        if msg == "" {
            fprintln(&args.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(" "));
        } else {
            fprint(&fmt_sprintf(&("INFO: ".to_string() + msg), args));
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
            Err(err) => panic!("{}", err),
        };
        fprintln(&log_json);
    }

    fn quiet(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        self.pretty(msg, args);
    }

    fn pretty(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        if msg == "" {
            fprintln(&args.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(" "));
        } else {
            fprint(&fmt_sprintf(&("ERRO: ".to_string() + msg), args));
        }
    }
}

// Error :
pub fn error(msg: &str, data: &[&dyn std::fmt::Display]) {
    if DISABLE_LOG.load(Ordering::SeqCst) {
        return;
    }
    console_log(&ERROR_MESSAGE, msg, data);
}

// Info :
pub fn info(msg: &str, data: &[&dyn std::fmt::Display]) {
    if DISABLE_LOG.load(Ordering::SeqCst) {
        return;
    }
    console_log(&INFO, msg, data);
}

// Startup :
pub fn startup(msg: &str, data: &[&dyn std::fmt::Display]) {
    if DISABLE_LOG.load(Ordering::SeqCst) {
        return;
    }
    console_log(&STARTUP, msg, data);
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
            Err(err) => panic!("{}", err),
        };
        fprintln(&log_json);
    }

    fn quiet(&self, _msg: &str, _args: &[&dyn std::fmt::Display]) {}

    fn pretty(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        if msg == "" {
            fprintln(&args.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(" "));
        } else {
            fprint(&fmt_sprintf(msg, args));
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
            Err(err) => panic!("{}", err),
        };
        fprintln(&log_json);
    }

    fn quiet(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        self.pretty(msg, args);
    }

    fn pretty(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        if msg == "" {
            fprintln(&args.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(" "));
        } else {
            fprint(&fmt_sprintf(&("WARN: ".to_string() + msg), args));
        }
    }
}

// Warning :
pub fn warning(msg: &str, data: &[&dyn std::fmt::Display]) {
    if DISABLE_LOG.load(Ordering::SeqCst) {
        return;
    }
    console_log(&WARNING_MESSAGE, msg, data);
}
