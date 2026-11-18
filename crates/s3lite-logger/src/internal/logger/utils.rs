//! PORT OF go-src/internal/logger/utils.go (69 lines)
#![warn(unused_must_use)]
use crate::prelude::*;

use std::sync::LazyLock;

use crate::internal::color;

pub(crate) static ANSI_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new("(\x1b[^m]*m)").unwrap());

// Print ANSI Control escape
pub(crate) fn ansi_escape(format: &str, args: &[&dyn std::fmt::Display]) {
    let esc = "\x1b";
    print!("{}{}", esc, fmt_sprintf(format, args));
}

pub(crate) fn ansi_move_right(n: usize) {
    if color::is_terminal() {
        ansi_escape("[%dC", &[&n]);
    }
}

pub(crate) fn ansi_save_attributes() {
    if color::is_terminal() {
        ansi_escape("7", &[]);
    }
}

pub(crate) fn ansi_restore_attributes() {
    if color::is_terminal() {
        ansi_escape("8", &[]);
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
pub(crate) fn log_ignore_error(err: Option<&Error>) -> bool {
    let Some(err) = err else { return true };
    // errors.Is(err, context.Canceled) || errors.Is(err, http.ErrServerClosed) || err.Error() == "drive not found"
    errors_is_msg(err, "context canceled")
        || errors_is_msg(err, "http: Server closed")
        || err.to_string() == "drive not found"
}

// ---- helpers standing in for Go stdlib (fmt / errors) ----

// errors_Is_msg - stand-in for errors.Is(err, sentinel): walks the error chain comparing messages.
pub fn errors_is_msg(err: &Error, message: &str) -> bool {
    err.chain().any(|cause| cause.to_string() == message)
}

// errors_Is - stand-in for errors.Is(err, target)
pub fn error_matches(err: &Error, target: &Error) -> bool {
    let target_text = target.to_string();
    err.chain().any(|cause| cause.to_string() == target_text)
}

// fmt_Sprintf - minimal stand-in for fmt.Sprintf (verbs consume args in order).
pub fn fmt_sprintf(format: &str, args: &[&dyn std::fmt::Display]) -> String {
    let mut out = String::new();
    let mut it = format.chars().peekable();
    let mut ai = 0usize;
    while let Some(character) = it.next() {
        if character != '%' {
            out.push(character);
            continue;
        }
        while it.next_if(|n| "+-# 0123456789.".contains(*n)).is_some() {}
        match it.next() {
            None => out.push_str("%!(NOVERB)"),
            Some('%') => out.push('%'),
            Some(value) => {
                out.push_str(&format_verb(value, args.get(ai)));
                ai += usize::from(ai < args.len());
            }
        }
    }
    out
}

// formatVerb renders the argument of one verb; `%q` quotes it, a missing argument is reported in the output.
fn format_verb(verb: char, arg: Option<&&dyn std::fmt::Display>) -> String {
    let Some(arg) = arg else { return format!("%!{verb}(MISSING)") };
    let text = arg.to_string();
    if verb == 'q' { format!("{text:?}") } else { text }
}

// fmt_Sprint - stand-in for fmt.Sprint(args...)
pub fn fmt_sprint(args: &[&dyn std::fmt::Display]) -> String {
    args.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join("")
}
