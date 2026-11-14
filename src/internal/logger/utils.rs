//! PORT OF go-src/internal/logger/utils.go (69 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use once_cell::sync::Lazy;

use crate::internal::color;

pub static ansiRE: Lazy<regex::Regex> = Lazy::new(|| regex::Regex::new("(\x1b[^m]*m)").unwrap());

// Print ANSI Control escape
pub fn ansiEscape(format: &str, args: &[&dyn std::fmt::Display]) {
    let Esc = "\x1b";
    print!("{}{}", Esc, fmt_Sprintf(format, args));
}

pub fn ansiMoveRight(n: usize) {
    if cfg!(windows) {
        return;
    }
    if color::IsTerminal() {
        ansiEscape("[%dC", &[&n]);
    }
}

pub fn ansiSaveAttributes() {
    if cfg!(windows) {
        return;
    }
    if color::IsTerminal() {
        ansiEscape("7", &[]);
    }
}

pub fn ansiRestoreAttributes() {
    if cfg!(windows) {
        return;
    }
    if color::IsTerminal() {
        ansiEscape("8", &[]);
    }
}

/// Flexible "optional error" argument of the log* shims (Go `err error`): accepts `Option<&Error>`, `&Error`,
/// `Error`, `Option<Error>`, `Result<T, Error>` and references to those.
pub trait AsLogErr {
    fn as_log_err(&self) -> Option<&Error>;
}
impl AsLogErr for Error {
    fn as_log_err(&self) -> Option<&Error> { Some(self) }
}
impl<'a> AsLogErr for Option<&'a Error> {
    fn as_log_err(&self) -> Option<&Error> { *self }
}
impl AsLogErr for Option<Error> {
    fn as_log_err(&self) -> Option<&Error> { self.as_ref() }
}
impl<T> AsLogErr for std::result::Result<T, Error> {
    fn as_log_err(&self) -> Option<&Error> { self.as_ref().err() }
}
impl<T: AsLogErr + ?Sized> AsLogErr for &T {
    fn as_log_err(&self) -> Option<&Error> { (**self).as_log_err() }
}

// logIgnoreError if true,the error will ignore.
pub fn logIgnoreError(err: Option<&Error>) -> bool {
    let err = match err {
        None => return true,
        Some(e) => e,
    };
    // errors.Is(err, context.Canceled) || errors.Is(err, http.ErrServerClosed) || err.Error() == "drive not found"
    errors_Is_msg(err, "context canceled")
        || errors_Is_msg(err, "http: Server closed")
        || err.to_string() == "drive not found"
}

// ---- helpers standing in for Go stdlib (fmt / errors) ----

// errors_Is_msg - stand-in for errors.Is(err, sentinel): walks the error chain comparing messages.
pub fn errors_Is_msg(err: &Error, msg: &str) -> bool {
    err.chain().any(|c| c.to_string() == msg)
}

// errors_Is - stand-in for errors.Is(err, target)
pub fn errors_Is(err: &Error, target: &Error) -> bool {
    let t = target.to_string();
    err.chain().any(|c| c.to_string() == t)
}

// fmt_Sprintf - minimal stand-in for fmt.Sprintf (verbs consume args in order).
pub fn fmt_Sprintf(format: &str, args: &[&dyn std::fmt::Display]) -> String {
    let mut out = String::new();
    let mut it = format.chars().peekable();
    let mut ai = 0usize;
    while let Some(c) = it.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        while let Some(&n) = it.peek() {
            if "+-# 0123456789.".contains(n) {
                it.next();
            } else {
                break;
            }
        }
        match it.next() {
            None => out.push_str("%!(NOVERB)"),
            Some('%') => out.push('%'),
            Some(v) => {
                if ai < args.len() {
                    let s = args[ai].to_string();
                    ai += 1;
                    if v == 'q' {
                        out.push_str(&format!("{:?}", s));
                    } else {
                        out.push_str(&s);
                    }
                } else {
                    out.push_str(&format!("%!{}(MISSING)", v));
                }
            }
        }
    }
    out
}

// fmt_Sprint - stand-in for fmt.Sprint(args...)
pub fn fmt_Sprint(args: &[&dyn std::fmt::Display]) -> String {
    args.iter().map(|a| a.to_string()).collect::<Vec<_>>().join("")
}
