//! PORT OF go-src/internal/color/color.go (160 lines)
#![warn(unused_must_use)]

use std::io::IsTerminal as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::LazyLock;

// TODO(port): github.com/fatih/color replaced by raw ANSI escapes.
// color.NoColor global
static NO_COLOR: LazyLock<AtomicBool> = LazyLock::new(|| {
    AtomicBool::new(no_color_at_startup(
        std::env::var("TERM").ok().as_deref(),
        std::env::var_os("NO_COLOR").is_some(),
        std::io::stdout().is_terminal(),
    ))
});

// noColorAtStartup: colors are off on a dumb terminal, when NO_COLOR is set, and when stdout is not a terminal.
fn no_color_at_startup(term: Option<&str>, no_color_set: bool, stdout_is_terminal: bool) -> bool {
    term == Some("dumb") || no_color_set || !stdout_is_terminal
}

// fatih/color attribute codes
const BOLD_: u8 = 1;
const FG_BLACK: u8 = 30;
const FG_RED_: u8 = 31;
const FG_GREEN: u8 = 32;
const FG_YELLOW: u8 = 33;
const FG_BLUE: u8 = 34;
const FG_WHITE_: u8 = 37;
const BG_RED_: u8 = 41;
const BG_YELLOW_: u8 = 43;

// Evaluated once, like the Go package-level var initializers.
static INITIAL_IS_TERMINAL: LazyLock<bool> = LazyLock::new(|| !NO_COLOR.load(Ordering::SeqCst));

/// Check if we stderr, stdout are dumb terminals, we do not apply
/// ansi coloring on dumb terminals.
pub fn is_terminal() -> bool {
    !NO_COLOR.load(Ordering::SeqCst)
}

/// Mirrors `color.New(attrs...).SprintFunc()` when IsTerminal() was true at init
/// (the closure still honours color.NoColor at call time), else plain fmt.Sprint.
fn paint(attrs: &[u8], s: &str) -> String {
    paint_if(*INITIAL_IS_TERMINAL && !NO_COLOR.load(Ordering::SeqCst), attrs, s)
}

// paintIf wraps `s` in the SGR escape sequences for `attrs` when `enabled`, else returns it unchanged.
fn paint_if(enabled: bool, attrs: &[u8], s: &str) -> String {
    if !enabled {
        return s.to_string();
    }
    let codes: Vec<String> = attrs.iter().map(std::string::ToString::to_string).collect();
    format!("\x1b[{}m{}\x1b[0m", codes.join(";"), s)
}

// Go's `func(format string, a ...any) string` vars take the already formatted string here
// (use `format!(...)` at the call site).

pub fn bold(s: &str) -> String {
    paint(&[BOLD_], s)
}

pub fn red_bold(s: &str) -> String {
    paint(&[FG_RED_, BOLD_], s)
}

pub fn red(s: &str) -> String {
    paint(&[FG_RED_], s)
}

pub fn blue(s: &str) -> String {
    paint(&[FG_BLUE], s)
}

pub fn yellow(s: &str) -> String {
    paint(&[FG_YELLOW], s)
}

pub fn green(s: &str) -> String {
    paint(&[FG_GREEN], s)
}

pub fn yellow_bold(s: &str) -> String {
    paint(&[FG_YELLOW, BOLD_], s)
}

pub fn bg_yellow(s: &str) -> String {
    paint(&[BG_YELLOW_], s)
}

pub fn black(s: &str) -> String {
    paint(&[FG_BLACK], s)
}

pub fn fg_red(s: &str) -> String {
    paint(&[FG_RED_], s)
}

pub fn bg_red(s: &str) -> String {
    paint(&[BG_RED_], s)
}

pub fn fg_white(s: &str) -> String {
    paint(&[FG_WHITE_], s)
}

pub fn turn_off() {
    NO_COLOR.store(true, Ordering::SeqCst);
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
