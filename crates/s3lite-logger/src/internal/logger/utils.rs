//! PORT OF go-src/internal/logger/utils.go (69 lines)
#![warn(unused_must_use)]
use crate::prelude::Error;
use base64::Engine as _;
use crate::internal::logger::reqinfo::ReqInfoPtr as _;
use crate::internal::store::Store as _;

/// The ANSI cursor escapes around the lines of the fatal banner: they save the text color of the message, restore it
/// and move the cursor behind the banner. They are written only while colors are on.
#[derive(Debug, Clone, Copy)]
pub struct BannerEscapes {
    enabled: bool,
}

impl BannerEscapes {
    pub fn new(enabled: bool) -> Self {
        BannerEscapes { enabled }
    }

    /// Saves the attributes of the cursor.
    pub fn save_attributes(&self, out: &mut dyn std::io::Write) -> std::io::Result<()> {
        self.write(out, "\x1b7")
    }

    /// Restores the attributes of the cursor.
    pub fn restore_attributes(&self, out: &mut dyn std::io::Write) -> std::io::Result<()> {
        self.write(out, "\x1b8")
    }

    /// Moves the cursor `columns` to the right.
    pub fn move_right(&self, out: &mut dyn std::io::Write, columns: usize) -> std::io::Result<()> {
        self.write(out, &format!("\x1b[{columns}C"))
    }

    fn write(&self, out: &mut dyn std::io::Write, escape: &str) -> std::io::Result<()> {
        if self.enabled {
            out.write_all(escape.as_bytes())
        } else {
            Ok(())
        }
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

// errors.Is(err, context.Canceled) || errors.Is(err, http.ErrServerClosed) || err.Error() == "drive not found"
pub(crate) fn is_ignored_error(err: &Error) -> bool {
    errors_is_msg(err, "context canceled") || errors_is_msg(err, "http: Server closed") || err.to_string() == "drive not found"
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
