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
pub const ConsoleLoggerTgt: &str = "console+http";

// ExitFunc is called by Fatal() class functions, by default it calls os.Exit()
pub static ExitFunc: LazyLock<parking_lot::RwLock<Arc<dyn Fn(i32) + Send + Sync>>> =
    LazyLock::new(|| parking_lot::RwLock::new(Arc::new(|code: i32| std::process::exit(code))));

// exitProcess calls ExitFunc without holding its lock (an exit callback may replace it).
fn exitProcess(code: i32) {
    let exit = ExitFunc.read().clone();
    exit(code);
}

// fmt.Fprint(Output, ...) / fmt.Fprintln(Output, ...) helpers
pub(crate) fn Fprint(s: &str) {
    let _ = Output.lock().write_all(s.as_bytes());
}

pub(crate) fn Fprintln(s: &str) {
    let mut o = Output.lock();
    let _ = o.write_all(s.as_bytes());
    let _ = o.write_all(b"\n");
}

// Logger interface describes the methods that need to be implemented to satisfy the interface requirements.
pub trait Logger {
    fn json(&self, msg: &str, args: &[&dyn std::fmt::Display]);
    fn quiet(&self, msg: &str, args: &[&dyn std::fmt::Display]);
    fn pretty(&self, msg: &str, args: &[&dyn std::fmt::Display]);
}

pub fn consoleLog(console: &dyn Logger, msg: &str, args: &[&dyn std::fmt::Display]) {
    if jsonFlag.load(Ordering::SeqCst) {
        // Strip escape control characters from json message
        let msg = ansiRE.replace_all(msg, regex::NoExpand("")).to_string();
        console.json(&msg, args);
    } else if quietFlag.load(Ordering::SeqCst) {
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
pub fn Fatal(err: impl AsLogErr, msg: impl AsRef<str>, data: &[&dyn std::fmt::Display]) {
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
            fmt_Sprint(data)
        } else {
            "a fatal error".to_string()
        }
    } else {
        fmt_Sprintf(msg, data)
    };
    let f = errorFmtFunc.read().clone();
    consoleLog(&fatalMessage, &f(&msg, err, jsonFlag.load(Ordering::SeqCst)), &[]);
}

pub(crate) static fatalMessage: fatalMsg = fatalMsg;

pub(crate) struct fatalMsg;

impl Logger for fatalMsg {
    fn json(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        let message: String;
        if msg != "" {
            message = fmt_Sprintf(msg, args);
        } else {
            message = fmt_Sprint(args);
        }
        let logJSON = serde_json::to_string(&log::Entry {
            Level: FatalKind.to_string(),
            Message: message.clone(),
            Time: Timestamp::now(),
            Trace: Some(log::Trace {
                Message: message,
                Source: vec![getSource(6)],
                ..Default::default()
            }),
            ..Default::default()
        });
        let logJSON = match logJSON {
            Ok(j) => j,
            Err(err) => panic!("{}", err),
        };
        Fprintln(&logJSON);
        exitProcess(1);
    }

    fn quiet(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        self.pretty(msg, args);
    }

    fn pretty(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        // Build the passed error message
        let errMsg = fmt_Sprintf(msg, args);

        let mut tagPrinted = false;

        // Print the error message: the following code takes care
        // of splitting error text and always pretty printing the
        // red banner along with the error message. Since the error
        // message itself contains some colored text, we needed
        // to use some ANSI control escapes to cursor color state
        // and freely move in the screen.
        for line in errMsg.split('\n') {
            if line.is_empty() {
                // No more text to print, just quit.
                break;
            }

            // Save the attributes of the current cursor helps
            // us save the text color of the passed error message
            ansiSaveAttributes();
            // Print banner with or without the log tag
            if !tagPrinted {
                Fprint(&logBanner);
                tagPrinted = true;
            } else {
                Fprint(&emptyBanner);
            }
            // Restore the text color of the error message
            ansiRestoreAttributes();
            ansiMoveRight(bannerWidth);
            // Continue  error message printing
            Fprintln(line);
        }

        // Exit because this is a fatal error message
        exitProcess(1);
    }
}

pub(crate) const logTag: &str = "FATAL";
pub(crate) static logBanner: LazyLock<String> = LazyLock::new(|| color::BgRed(&color::FgWhite(&color::Bold(logTag))) + " ");
pub(crate) static emptyBanner: LazyLock<String> = LazyLock::new(|| color::BgRed(&logTag.chars().map(|_| ' ').collect::<String>()) + " ");
pub(crate) const bannerWidth: usize = logTag.len() + 1;

pub(crate) struct infoMsg;

pub(crate) static info: infoMsg = infoMsg;

impl Logger for infoMsg {
    fn json(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        let message: String;
        if msg != "" {
            message = fmt_Sprintf(msg, args);
        } else {
            message = fmt_Sprint(args);
        }
        let logJSON = serde_json::to_string(&log::Entry {
            Level: InfoKind.to_string(),
            Message: message,
            Time: Timestamp::now(),
            ..Default::default()
        });
        let logJSON = match logJSON {
            Ok(j) => j,
            Err(err) => panic!("{}", err),
        };
        Fprintln(&logJSON);
    }

    fn quiet(&self, _msg: &str, _args: &[&dyn std::fmt::Display]) {}

    fn pretty(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        if msg == "" {
            Fprintln(&args.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(" "));
        } else {
            Fprint(&fmt_Sprintf(&("INFO: ".to_string() + msg), args));
        }
    }
}

pub struct errorMsg;

pub static errorMessage: errorMsg = errorMsg;

impl Logger for errorMsg {
    fn json(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        let message: String;
        if msg != "" {
            message = fmt_Sprintf(msg, args);
        } else {
            message = fmt_Sprint(args);
        }
        let logJSON = serde_json::to_string(&log::Entry {
            Level: ErrorKind.to_string(),
            Message: message.clone(),
            Time: Timestamp::now(),
            Trace: Some(log::Trace {
                Message: message,
                Source: vec![getSource(6)],
                ..Default::default()
            }),
            ..Default::default()
        });
        let logJSON = match logJSON {
            Ok(j) => j,
            Err(err) => panic!("{}", err),
        };
        Fprintln(&logJSON);
    }

    fn quiet(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        self.pretty(msg, args);
    }

    fn pretty(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        if msg == "" {
            Fprintln(&args.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(" "));
        } else {
            Fprint(&fmt_Sprintf(&("ERRO: ".to_string() + msg), args));
        }
    }
}

// Error :
pub fn Error(msg: &str, data: &[&dyn std::fmt::Display]) {
    if DisableLog.load(Ordering::SeqCst) {
        return;
    }
    consoleLog(&errorMessage, msg, data);
}

// Info :
pub fn Info(msg: &str, data: &[&dyn std::fmt::Display]) {
    if DisableLog.load(Ordering::SeqCst) {
        return;
    }
    consoleLog(&info, msg, data);
}

// Startup :
pub fn Startup(msg: &str, data: &[&dyn std::fmt::Display]) {
    if DisableLog.load(Ordering::SeqCst) {
        return;
    }
    consoleLog(&startup, msg, data);
}

pub(crate) struct startupMsg;

pub(crate) static startup: startupMsg = startupMsg;

impl Logger for startupMsg {
    fn json(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        let message: String;
        if msg != "" {
            message = fmt_Sprintf(msg, args);
        } else {
            message = fmt_Sprint(args);
        }
        let logJSON = serde_json::to_string(&log::Entry {
            Level: InfoKind.to_string(),
            Message: message,
            Time: Timestamp::now(),
            ..Default::default()
        });
        let logJSON = match logJSON {
            Ok(j) => j,
            Err(err) => panic!("{}", err),
        };
        Fprintln(&logJSON);
    }

    fn quiet(&self, _msg: &str, _args: &[&dyn std::fmt::Display]) {}

    fn pretty(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        if msg == "" {
            Fprintln(&args.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(" "));
        } else {
            Fprint(&fmt_Sprintf(msg, args));
        }
    }
}

pub(crate) struct warningMsg;

pub(crate) static warningMessage: warningMsg = warningMsg;

impl Logger for warningMsg {
    fn json(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        let message: String;
        if msg != "" {
            message = fmt_Sprintf(msg, args);
        } else {
            message = fmt_Sprint(args);
        }
        let logJSON = serde_json::to_string(&log::Entry {
            Level: WarningKind.to_string(),
            Message: message.clone(),
            Time: Timestamp::now(),
            Trace: Some(log::Trace {
                Message: message,
                Source: vec![getSource(6)],
                ..Default::default()
            }),
            ..Default::default()
        });
        let logJSON = match logJSON {
            Ok(j) => j,
            Err(err) => panic!("{}", err),
        };
        Fprintln(&logJSON);
    }

    fn quiet(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        self.pretty(msg, args);
    }

    fn pretty(&self, msg: &str, args: &[&dyn std::fmt::Display]) {
        if msg == "" {
            Fprintln(&args.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(" "));
        } else {
            Fprint(&fmt_Sprintf(&("WARN: ".to_string() + msg), args));
        }
    }
}

// Warning :
pub fn Warning(msg: &str, data: &[&dyn std::fmt::Display]) {
    if DisableLog.load(Ordering::SeqCst) {
        return;
    }
    consoleLog(&warningMessage, msg, data);
}
