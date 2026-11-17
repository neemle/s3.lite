//! PORT OF go-src/internal/color/color.go (160 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::io::IsTerminal as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::LazyLock;

// TODO(port): github.com/fatih/color replaced by raw ANSI escapes.
// color.NoColor global
static NoColor: LazyLock<AtomicBool> = LazyLock::new(|| {
    AtomicBool::new(noColorAtStartup(
        std::env::var("TERM").ok().as_deref(),
        std::env::var_os("NO_COLOR").is_some(),
        std::io::stdout().is_terminal(),
    ))
});

// noColorAtStartup: colors are off on a dumb terminal, when NO_COLOR is set, and when stdout is not a terminal.
fn noColorAtStartup(term: Option<&str>, noColorSet: bool, stdoutIsTerminal: bool) -> bool {
    term == Some("dumb") || noColorSet || !stdoutIsTerminal
}

// fatih/color attribute codes
const Bold_: u8 = 1;
const FgBlack: u8 = 30;
const FgRed_: u8 = 31;
const FgGreen: u8 = 32;
const FgYellow: u8 = 33;
const FgBlue: u8 = 34;
const FgCyan: u8 = 36;
const FgWhite_: u8 = 37;
const BgRed_: u8 = 41;
const BgYellow_: u8 = 43;

// Evaluated once, like the Go package-level var initializers.
static initialIsTerminal: LazyLock<bool> = LazyLock::new(|| !NoColor.load(Ordering::SeqCst));

/// Check if we stderr, stdout are dumb terminals, we do not apply
/// ansi coloring on dumb terminals.
pub fn IsTerminal() -> bool {
    !NoColor.load(Ordering::SeqCst)
}

/// Mirrors `color.New(attrs...).SprintFunc()` when IsTerminal() was true at init
/// (the closure still honours color.NoColor at call time), else plain fmt.Sprint.
fn paint(attrs: &[u8], s: &str) -> String {
    paintIf(*initialIsTerminal && !NoColor.load(Ordering::SeqCst), attrs, s)
}

// paintIf wraps `s` in the SGR escape sequences for `attrs` when `enabled`, else returns it unchanged.
fn paintIf(enabled: bool, attrs: &[u8], s: &str) -> String {
    if !enabled {
        return s.to_string();
    }
    let codes: Vec<String> = attrs.iter().map(|a| a.to_string()).collect();
    format!("\x1b[{}m{}\x1b[0m", codes.join(";"), s)
}

// Go's `func(format string, a ...any) string` vars take the already formatted string here
// (use `format!(...)` at the call site).

pub fn Bold(s: &str) -> String {
    paint(&[Bold_], s)
}

pub fn RedBold(s: &str) -> String {
    paint(&[FgRed_, Bold_], s)
}

pub fn RedBoldf(s: &str) -> String {
    paint(&[FgRed_, Bold_], s)
}

pub fn Red(s: &str) -> String {
    paint(&[FgRed_], s)
}

pub fn Blue(s: &str) -> String {
    paint(&[FgBlue], s)
}

pub fn Yellow(s: &str) -> String {
    paint(&[FgYellow], s)
}

pub fn Green(s: &str) -> String {
    paint(&[FgGreen], s)
}

pub fn Greenf(s: &str) -> String {
    paint(&[FgGreen], s)
}

pub fn GreenBold(s: &str) -> String {
    paint(&[FgGreen, Bold_], s)
}

pub fn CyanBold(s: &str) -> String {
    paint(&[FgCyan, Bold_], s)
}

pub fn YellowBold(s: &str) -> String {
    paint(&[FgYellow, Bold_], s)
}

pub fn BlueBold(s: &str) -> String {
    paint(&[FgBlue, Bold_], s)
}

pub fn BgYellow(s: &str) -> String {
    paint(&[BgYellow_], s)
}

pub fn Black(s: &str) -> String {
    paint(&[FgBlack], s)
}

pub fn FgRed(s: &str) -> String {
    paint(&[FgRed_], s)
}

pub fn BgRed(s: &str) -> String {
    paint(&[BgRed_], s)
}

pub fn FgWhite(s: &str) -> String {
    paint(&[FgWhite_], s)
}

pub fn TurnOff() {
    NoColor.store(true, Ordering::SeqCst);
}

pub fn TurnOn() {
    NoColor.store(false, Ordering::SeqCst);
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
