//! pkg shim `console` (owner: G5) -- pkg/console
//! (colored console printing helpers: Print*/Debug*/Info*/Error*/Fatal*, SetColor/Colorize)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use crate::prelude::*;

use std::sync::LazyLock;
use parking_lot::RwLock as PLRwLock;
use std::fmt::Display;
use std::io::{IsTerminal, Write};

// extra crates: none

/// Theme: key -> ANSI SGR prefix (e.g. "\x1b[1;31m"); empty = no color.
static Theme: LazyLock<PLRwLock<HashMap<String, String>>> = LazyLock::new(|| {
    let mut m = HashMap::new();
    m.insert("Debug".to_string(), "\x1b[37m".to_string()); // FgWhite
    m.insert("Fatal".to_string(), "\x1b[31m".to_string()); // FgRed
    m.insert("Error".to_string(), "\x1b[31m".to_string()); // FgRed
    m.insert("Info".to_string(), "\x1b[36m".to_string()); // FgCyan
    m.insert("Print".to_string(), String::new());
    PLRwLock::new(m)
});

const ansiReset: &str = "\x1b[0m";

// Decided once from the environment and never changed afterwards.
static colorEnabled: LazyLock<bool> = LazyLock::new(|| {
    // NO_COLOR convention, and only colorize terminals.
    let off = std::env::var_os("NO_COLOR").is_some() || !std::io::stdout().is_terminal();
    !off
});

/// IsColorOn - reports whether colored output is enabled.
pub fn IsColorOn() -> bool {
    *colorEnabled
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
pub fn SetColor<C: IntoColor>(key: &str, value: C) {
    Theme.write().insert(key.to_string(), value.into_prefix());
}

/// Colorize - applies the color of theme key to the data when color output is on.
pub fn Colorize(key: &str, data: impl Display) -> String {
    ColorizeIf(key, data, IsColorOn())
}

/// ColorizeIf - applies the color of theme key to the data when `on` is true (an unknown or uncolored key leaves it).
pub fn ColorizeIf(key: &str, data: impl Display, on: bool) -> String {
    let s = data.to_string();
    if !on {
        return s;
    }
    match Theme.read().get(key) {
        Some(p) if !p.is_empty() => format!("{}{}{}", p, s, ansiReset),
        _ => s,
    }
}

/// ProgramName - the base name of the program (filepath.Split(os.Args[0])).
pub fn ProgramName() -> String {
    let a0 = std::env::args().next().unwrap_or_default();
    a0.rsplit(['/', std::path::MAIN_SEPARATOR]).next().unwrap_or("").to_string()
}

// colorizeFor - like Colorize but for the stream the message goes to (Go checks the tty of that stream).
fn colorizeFor(key: &str, s: String, tty: bool) -> String {
    ColorizeIf(key, s, tty && std::env::var_os("NO_COLOR").is_none())
}

/// TaggedLine - the line a tagged message prints and where it goes (true = stdout): Info -> stdout "prog: msg",
/// Error / Fatal -> stderr "prog: <ERROR> msg", Debug -> stderr "prog: <DEBUG> msg". `tty` is whether that stream is
/// a terminal (only terminals get colors).
pub fn TaggedLine(tag: &str, text: &str, tty: bool) -> (bool, String) {
    let prog = ProgramName();
    match tag {
        "Info" => (true, colorizeFor(tag, format!("{}: {}", prog, text), tty)),
        "Debug" => (false, colorizeFor(tag, format!("{}: <DEBUG> {}", prog, text), tty)),
        _ => (false, colorizeFor(tag, format!("{}: <ERROR> {}", prog, text), tty)),
    }
}

// emitTagged prints the tagged kinds. Without arguments (empty text for the *ln forms) Go prints nothing.
fn emitTagged(tag: &str, text: String, nargs: usize) {
    if nargs == 0 {
        return;
    }
    let to_stdout = tag == "Info";
    let tty = if to_stdout { std::io::stdout().is_terminal() } else { std::io::stderr().is_terminal() };
    match TaggedLine(tag, &text, tty) {
        (true, line) => out(&line),
        (false, line) => errOut(&line),
    }
}

// nargsOf - how many operands a ConsoleArgs value holds (an str / String is one operand)
fn nargsOf<A: ConsoleArgs + ?Sized>(a: &A) -> usize {
    a.count()
}

fn out(s: &str) {
    let so = std::io::stdout();
    let mut so = so.lock();
    let _ = so.write_all(s.as_bytes());
    let _ = so.flush();
}

fn errOut(s: &str) {
    let se = std::io::stderr();
    let mut se = se.lock();
    let _ = se.write_all(s.as_bytes());
    let _ = se.flush();
}

/// Eraseline - print in a new line and adjust to top so the ongoing progress bar is not overwritten.
pub fn Eraseline() {
    out("\x1b[2K\n");
    out("\x1b[A");
}

/// Lines - joins the arguments like fmt.Sprintln (space separated, trailing newline).
fn sprintln<T: Display>(args: &[T]) -> String {
    let mut s = args.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(" ");
    s.push('\n');
    s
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
pub fn Print<A: ConsoleArgs + ?Sized>(data: &A) {
    out(&data.join_plain());
}

/// Printf - formatted print to stdout (the Rust caller already formatted the string).
pub fn Printf(format: &str) {
    out(format);
}

/// Println - prints to stdout followed by a newline.
pub fn Println<A: ConsoleArgs + ?Sized>(data: &A) {
    out(&data.join_ln());
}

// ---- debug ----

/// Debug - prints in the "Debug" theme to stdout.
pub fn Debug<A: ConsoleArgs + ?Sized>(data: &A) {
    emitTagged("Debug", data.join_plain(), nargsOf(data));
}

/// Debugf - formatted debug print (callers pre-format the string, Rust has no printf).
// TODO(port): some call sites pass (format, &[&dyn Display]) -- use Debugf_ for that form.
pub fn Debugf(format: &str) {
    emitTagged("Debug", format.to_string(), 1);
}

/// Debugf_ - Go-style `Debugf(format, data...)`: each `%v`/`%s`/`%d` verb consumes one argument.
pub fn Debugf_(format: &str, data: &[&dyn Display]) {
    emitTagged("Debug", sprintf(format, data), data.len());
}

/// Debugln - prints in the "Debug" theme to stdout followed by a newline.
pub fn Debugln<A: ConsoleArgs + ?Sized>(data: &A) {
    emitTagged("Debug", data.join_ln(), nargsOf(data));
}

// ---- info ----

pub fn Info<A: ConsoleArgs + ?Sized>(data: &A) {
    emitTagged("Info", data.join_plain(), nargsOf(data));
}

pub fn Infof(format: &str) {
    emitTagged("Info", format.to_string(), 1);
}

pub fn Infoln<A: ConsoleArgs + ?Sized>(data: &A) {
    emitTagged("Info", data.join_ln(), nargsOf(data));
}

// ---- error ----

pub fn Error<A: ConsoleArgs + ?Sized>(data: &A) {
    emitTagged("Error", data.join_plain(), nargsOf(data));
}

pub fn Errorf(format: &str) {
    emitTagged("Error", format.to_string(), 1);
}

pub fn Errorln<A: ConsoleArgs + ?Sized>(data: &A) {
    emitTagged("Error", data.join_ln(), nargsOf(data));
}

// ---- fatal ----

/// Fatal - prints to stderr and exits with status 1.
pub fn Fatal<A: ConsoleArgs + ?Sized>(data: &A) -> ! {
    emitTagged("Fatal", data.join_plain(), nargsOf(data));
    std::process::exit(1)
}

pub fn Fatalf(format: &str) -> ! {
    emitTagged("Fatal", format.to_string(), 1);
    std::process::exit(1)
}

pub fn Fatalln<A: ConsoleArgs + ?Sized>(data: &A) -> ! {
    emitTagged("Fatal", data.join_ln(), nargsOf(data));
    std::process::exit(1)
}

/// sprintf - minimal Go-verb substitution: every `%<flags/width><verb>` (except `%%`)
/// consumes the next argument and is replaced with its Display form.
fn sprintf(format: &str, data: &[&dyn Display]) -> String {
    let mut res = String::with_capacity(format.len() + 16);
    let mut it = format.chars().peekable();
    let mut idx = 0;
    while let Some(c) = it.next() {
        if c != '%' {
            res.push(c);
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
        skipVerbFlags(&mut it);
        // verb
        it.next();
        res.push_str(&nextArg(data, &mut idx));
    }
    res
}

/// Skips the flags, width and precision characters of a verb.
fn skipVerbFlags(it: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    while it.next_if(|n| n.is_ascii_digit() || matches!(n, '+' | '-' | '#' | ' ' | '.')).is_some() {}
}

/// The Display form of the next argument, or Go's marker when the arguments ran out.
fn nextArg(data: &[&dyn Display], idx: &mut usize) -> String {
    let Some(arg) = data.get(*idx) else {
        return "%!v(MISSING)".to_string();
    };
    *idx += 1;
    arg.to_string()
}
