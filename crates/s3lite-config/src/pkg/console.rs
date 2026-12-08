//! pkg shim `console` (owner: G5) -- pkg/console
//! The printing helpers the server uses: plain output to stdout and the debug lines to stderr.
#![warn(unused_must_use)]
use parking_lot::RwLock;
use std::fmt::Display;
use std::io::{IsTerminal, Write};
use std::sync::LazyLock;

#[cfg(test)]
mod tests;

/// The color of the debug lines: an ANSI SGR prefix (white by default), empty for no color.
static DEBUG_COLOR: LazyLock<RwLock<String>> = LazyLock::new(|| RwLock::new("\x1b[37m".to_string()));

const ANSI_RESET: &str = "\x1b[0m";

/// SetDebugColor sets the SGR prefix of the debug lines; an empty prefix switches the color off.
pub fn set_debug_color(prefix: &str) {
    *DEBUG_COLOR.write() = prefix.to_string();
}

/// Arguments accepted by the `*ln` functions: a string is one operand, a list holds one operand per element.
pub trait ConsoleArgs {
    /// The operands of one call, each in its Display form.
    fn operands(&self) -> Vec<String>;
}

impl ConsoleArgs for str {
    fn operands(&self) -> Vec<String> {
        vec![self.to_string()]
    }
}

impl ConsoleArgs for String {
    fn operands(&self) -> Vec<String> {
        self.as_str().operands()
    }
}

impl<T: Display> ConsoleArgs for [T] {
    fn operands(&self) -> Vec<String> {
        self.iter().map(std::string::ToString::to_string).collect()
    }
}

impl<T: Display, const N: usize> ConsoleArgs for [T; N] {
    fn operands(&self) -> Vec<String> {
        self.as_slice().operands()
    }
}

/// Printf - prints the (already formatted) text to stdout.
pub fn printf(text: &str) {
    write_and_flush(&mut std::io::stdout().lock(), text);
}

/// Println - prints the operands to stdout, space separated, followed by a newline.
pub fn println<A: ConsoleArgs + ?Sized>(data: &A) {
    printf(&sprintln(&data.operands()));
}

/// Debugf - prints the (already formatted) text as a debug line.
pub fn debugf(text: &str) {
    emit_debug(text, 1);
}

/// Debugf_ - reference-style `Debugf(format, data...)`: each `%v`/`%s`/`%d` verb consumes one argument. Without
/// arguments nothing is printed.
pub fn debugf_(format: &str, data: &[&dyn Display]) {
    emit_debug(&sprintf(format, data), data.len());
}

/// Debugln - prints the operands as a debug line, space separated, followed by a newline. Without operands nothing
/// is printed.
pub fn debugln<A: ConsoleArgs + ?Sized>(data: &A) {
    let operands = data.operands();
    emit_debug(&sprintln(&operands), operands.len());
}

/// Writes a debug line to stderr; colored when stderr is a terminal and NO_COLOR is not set.
fn emit_debug(text: &str, operand_count: usize) {
    emit_debug_to(text, operand_count, &mut write_debug);
}

fn emit_debug_to(text: &str, operand_count: usize, output: &mut dyn FnMut(&str)) {
    if operand_count == 0 {
        return;
    }
    output(text);
}

fn write_debug(text: &str) {
    let mut stderr = std::io::stderr().lock();
    let line = {
        let color = DEBUG_COLOR.read();
        let terminal = stderr.is_terminal();
        let no_color = std::env::var_os("NO_COLOR").is_some();
        debug_line(&color, text, terminal, no_color, &program_name())
    };
    write_and_flush(&mut stderr, &line);
}

fn write_and_flush(output: &mut dyn Write, text: &str) {
    let _ = output.write_all(text.as_bytes());
    let _ = output.flush();
}

/// The debug line `prog: <DEBUG> text`, wrapped in the color only for a terminal and without NO_COLOR.
fn debug_line(color: &str, text: &str, stream_is_terminal: bool, no_color: bool, program: &str) -> String {
    let line = format!("{program}: <DEBUG> {text}");
    if stream_is_terminal && !no_color && !color.is_empty() {
        return format!("{color}{line}{ANSI_RESET}");
    }
    line
}

/// The base name of the program (filepath.Split(os.Args[0])).
fn program_name() -> String {
    program_name_from(std::env::args().next().as_deref()).to_owned()
}

fn program_name_from(program: Option<&str>) -> &str {
    program.unwrap_or_default().rsplit(['/', std::path::MAIN_SEPARATOR]).next().unwrap_or_default()
}

/// Sprintln - joins the operands like fmt.Sprintln (space separated, trailing newline).
fn sprintln(operands: &[String]) -> String {
    operands.join(" ") + "\n"
}

/// sprintf - minimal reference-verb substitution: every `%<flags/width><verb>` (except `%%`)
/// consumes the next argument and is replaced with its Display form.
fn sprintf(format: &str, data: &[&dyn Display]) -> String {
    let mut res = String::with_capacity(format.len() + 16);
    let mut chars = format.chars().peekable();
    let mut arguments = data.iter();
    while let Some(character) = chars.next() {
        if character != '%' {
            res.push(character);
            continue;
        }
        match chars.peek() {
            Some('%') => {
                chars.next();
                res.push('%');
            }
            None => res.push('%'),
            Some(_) => {
                // flags, width and precision, then the verb itself
                while chars.next_if(|next| next.is_ascii_digit() || matches!(next, '+' | '-' | '#' | ' ' | '.')).is_some() {}
                chars.next();
                // The reference's marker when the arguments ran out
                res.push_str(&arguments.next().map_or_else(|| "%!v(MISSING)".to_string(), |argument| argument.to_string()));
            }
        }
    }
    res
}
