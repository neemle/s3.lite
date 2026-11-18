//! pkg shim `console` (owner: G5) -- pkg/console
//! (colored console printing helpers: Print*/Debug*/Info*/Error*/Fatal*, SetColor/Colorize)
#![warn(unused_must_use)]
use crate::prelude::*;

use std::sync::LazyLock;
use parking_lot::RwLock as PLRwLock;
use std::fmt::Display;
use std::io::{IsTerminal, Write};

// extra crates: none

/// Theme: key -> ANSI SGR prefix (e.g. "\x1b[1;31m"); empty = no color.
static THEME: LazyLock<PLRwLock<HashMap<String, String>>> = LazyLock::new(|| {
    let mut theme = HashMap::new();
    theme.insert("Debug".to_string(), "\x1b[37m".to_string()); // FgWhite
    theme.insert("Fatal".to_string(), "\x1b[31m".to_string()); // FgRed
    theme.insert("Error".to_string(), "\x1b[31m".to_string()); // FgRed
    theme.insert("Info".to_string(), "\x1b[36m".to_string()); // FgCyan
    theme.insert("Print".to_string(), String::new());
    PLRwLock::new(theme)
});

const ANSI_RESET: &str = "\x1b[0m";

// Decided once from the environment and never changed afterwards.
static COLOR_ENABLED: LazyLock<bool> = LazyLock::new(|| {
    // NO_COLOR convention, and only colorize terminals.
    let off = std::env::var_os("NO_COLOR").is_some() || !std::io::stdout().is_terminal();
    !off
});

/// IsColorOn - reports whether colored output is enabled.
pub fn is_color_on() -> bool {
    *COLOR_ENABLED
}

/// Color is a stand-in for fatih/color.Color: an ANSI SGR prefix.
#[derive(Clone, Debug, Default)]
pub struct Color(pub String);

/// Types usable with SetColor.
pub trait IntoColor {
    fn into_prefix(self) -> String;
}
impl IntoColor for Color {
    fn into_prefix(self) -> String {
        self.0
    }
}
impl IntoColor for &Color {
    fn into_prefix(self) -> String {
        self.0.clone()
    }
}
impl IntoColor for String {
    fn into_prefix(self) -> String {
        self
    }
}
impl IntoColor for &str {
    fn into_prefix(self) -> String {
        self.to_string()
    }
}

/// SetColor sets a color for a theme key. Colors of other types (e.g. the `vendor::fcolor`
/// stand-in) are accepted through `IntoColor`; unsupported ones leave the entry uncolored.
pub fn set_color<C: IntoColor>(key: &str, value: C) {
    THEME.write().insert(key.to_string(), value.into_prefix());
}

/// Colorize - applies the color of theme key to the data when color output is on.
pub fn colorize(key: &str, data: impl Display) -> String {
    colorize_if(key, data, is_color_on())
}

/// ColorizeIf - applies the color of theme key to the data when `on` is true (an unknown or uncolored key leaves it).
pub fn colorize_if(key: &str, data: impl Display, on: bool) -> String {
    let text = data.to_string();
    if !on {
        return text;
    }
    match THEME.read().get(key) {
        Some(color) if !color.is_empty() => format!("{}{}{}", color, text, ANSI_RESET),
        _ => text,
    }
}

/// ProgramName - the base name of the program (filepath.Split(os.Args[0])).
pub fn program_name() -> String {
    let a0 = std::env::args().next().unwrap_or_default();
    a0.rsplit(['/', std::path::MAIN_SEPARATOR]).next().unwrap_or("").to_string()
}

// colorizeFor - like Colorize but for the stream the message goes to (Go checks the tty of that stream).
fn colorize_for(key: &str, text: String, tty: bool) -> String {
    colorize_if(key, text, tty && std::env::var_os("NO_COLOR").is_none())
}

/// TaggedLine - the line a tagged message prints and where it goes (true = stdout): Info -> stdout "prog: msg",
/// Error / Fatal -> stderr "prog: <ERROR> msg", Debug -> stderr "prog: <DEBUG> msg". `tty` is whether that stream is
/// a terminal (only terminals get colors).
pub fn tagged_line(tag: &str, text: &str, tty: bool) -> (bool, String) {
    let prog = program_name();
    match tag {
        "Info" => (true, colorize_for(tag, format!("{}: {}", prog, text), tty)),
        "Debug" => (false, colorize_for(tag, format!("{}: <DEBUG> {}", prog, text), tty)),
        _ => (false, colorize_for(tag, format!("{}: <ERROR> {}", prog, text), tty)),
    }
}

// emitTagged prints the tagged kinds. Without arguments (empty text for the *ln forms) Go prints nothing.
fn emit_tagged(tag: &str, text: String, nargs: usize) {
    if nargs == 0 {
        return;
    }
    let to_stdout = tag == "Info";
    let tty = if to_stdout { std::io::stdout().is_terminal() } else { std::io::stderr().is_terminal() };
    match tagged_line(tag, &text, tty) {
        (true, line) => out(&line),
        (false, line) => err_out(&line),
    }
}

// nargsOf - how many operands a ConsoleArgs value holds (an str / String is one operand)
fn nargs_of<A: ConsoleArgs + ?Sized>(arguments: &A) -> usize {
    arguments.count()
}

fn out(text: &str) {
    let so = std::io::stdout();
    let mut so = so.lock();
    let _ = so.write_all(text.as_bytes());
    let _ = so.flush();
}

fn err_out(text: &str) {
    let se = std::io::stderr();
    let mut se = se.lock();
    let _ = se.write_all(text.as_bytes());
    let _ = se.flush();
}

/// Lines - joins the arguments like fmt.Sprintln (space separated, trailing newline).
fn sprintln<T: Display>(args: &[T]) -> String {
    let mut line = args.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(" ");
    line.push('\n');
    line
}

/// Arguments accepted by the *ln / Print style functions: a string, or a list of displayable values.
pub trait ConsoleArgs {
    fn join_ln(&self) -> String;
    fn join_plain(&self) -> String;
    fn count(&self) -> usize {
        1
    }
}
impl ConsoleArgs for str {
    fn join_ln(&self) -> String {
        format!("{}\n", self)
    }
    fn join_plain(&self) -> String {
        self.to_string()
    }
}
impl ConsoleArgs for String {
    fn join_ln(&self) -> String {
        format!("{}\n", self)
    }
    fn join_plain(&self) -> String {
        self.clone()
    }
}
impl<T: Display> ConsoleArgs for [T] {
    fn join_ln(&self) -> String {
        sprintln(self)
    }
    fn join_plain(&self) -> String {
        self.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join("")
    }
    fn count(&self) -> usize {
        self.len()
    }
}
impl<T: Display, const N: usize> ConsoleArgs for [T; N] {
    fn join_ln(&self) -> String {
        sprintln(self.as_slice())
    }
    fn join_plain(&self) -> String {
        self.as_slice().join_plain()
    }
    fn count(&self) -> usize {
        N
    }
}
impl<T: Display> ConsoleArgs for Vec<T> {
    fn join_ln(&self) -> String {
        sprintln(self.as_slice())
    }
    fn join_plain(&self) -> String {
        self.as_slice().join_plain()
    }
    fn count(&self) -> usize {
        self.len()
    }
}
// ---- plain printing ----

/// Print - prints to stdout.
pub fn print<A: ConsoleArgs + ?Sized>(data: &A) {
    out(&data.join_plain());
}

/// Printf - formatted print to stdout (the Rust caller already formatted the string).
pub fn printf(format: &str) {
    out(format);
}

/// Println - prints to stdout followed by a newline.
pub fn println<A: ConsoleArgs + ?Sized>(data: &A) {
    out(&data.join_ln());
}

// ---- debug ----

/// Debug - prints in the "Debug" theme to stdout.
pub fn debug<A: ConsoleArgs + ?Sized>(data: &A) {
    emit_tagged("Debug", data.join_plain(), nargs_of(data));
}

/// Debugf - formatted debug print (callers pre-format the string, Rust has no printf).
// TODO(port): some call sites pass (format, &[&dyn Display]) -- use Debugf_ for that form.
pub fn debugf(format: &str) {
    emit_tagged("Debug", format.to_string(), 1);
}

/// Debugf_ - Go-style `Debugf(format, data...)`: each `%v`/`%s`/`%d` verb consumes one argument.
pub fn debugf_(format: &str, data: &[&dyn Display]) {
    emit_tagged("Debug", sprintf(format, data), data.len());
}

/// Debugln - prints in the "Debug" theme to stdout followed by a newline.
pub fn debugln<A: ConsoleArgs + ?Sized>(data: &A) {
    emit_tagged("Debug", data.join_ln(), nargs_of(data));
}

// ---- info ----

pub fn info<A: ConsoleArgs + ?Sized>(data: &A) {
    emit_tagged("Info", data.join_plain(), nargs_of(data));
}

// ---- error ----

pub fn error<A: ConsoleArgs + ?Sized>(data: &A) {
    emit_tagged("Error", data.join_plain(), nargs_of(data));
}

pub fn errorf(format: &str) {
    emit_tagged("Error", format.to_string(), 1);
}

// ---- fatal ----

/// Fatal - prints to stderr and exits with status 1.
pub fn log_fatal<A: ConsoleArgs + ?Sized>(data: &A) -> ! {
    emit_tagged("Fatal", data.join_plain(), nargs_of(data));
    std::process::exit(1)
}

/// sprintf - minimal Go-verb substitution: every `%<flags/width><verb>` (except `%%`)
/// consumes the next argument and is replaced with its Display form.
fn sprintf(format: &str, data: &[&dyn Display]) -> String {
    let mut res = String::with_capacity(format.len() + 16);
    let mut it = format.chars().peekable();
    let mut index = 0;
    while let Some(character) = it.next() {
        if character != '%' {
            res.push(character);
            continue;
        }
        match it.peek() {
            Some('%') => {
                it.next();
                res.push('%');
                continue;
            }
            None => {
                res.push('%');
                continue;
            }
            _ => {}
        }
        skip_verb_flags(&mut it);
        // verb
        it.next();
        res.push_str(&next_arg(data, &mut index));
    }
    res
}

/// Skips the flags, width and precision characters of a verb.
fn skip_verb_flags(it: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    while it.next_if(|n| n.is_ascii_digit() || matches!(n, '+' | '-' | '#' | ' ' | '.')).is_some() {}
}

/// The Display form of the next argument, or Go's marker when the arguments ran out.
fn next_arg(data: &[&dyn Display], index: &mut usize) -> String {
    let Some(arg) = data.get(*index) else {
        return "%!v(MISSING)".to_string();
    };
    *index += 1;
    arg.to_string()
}

pub fn errorln<A: ConsoleArgs + ?Sized>(data: &A) {
    emit_tagged("Error", data.join_ln(), nargs_of(data));
}

pub fn fatalf(format: &str) -> ! {
    emit_tagged("Fatal", format.to_string(), 1);
    std::process::exit(1)
}

pub fn fatalln<A: ConsoleArgs + ?Sized>(data: &A) -> ! {
    emit_tagged("Fatal", data.join_ln(), nargs_of(data));
    std::process::exit(1)
}

pub fn infoln<A: ConsoleArgs + ?Sized>(data: &A) {
    emit_tagged("Info", data.join_ln(), nargs_of(data));
}
