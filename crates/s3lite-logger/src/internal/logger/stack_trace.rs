//! The stack of the running thread as the log entries show it (`file:line:function()` lines).
//!
//! Go's `runtime.Caller` has no counterpart in Rust, so the text of `std::backtrace::Backtrace` is parsed. Frames carry a
//! file and a line only when the binary has debug information.
use std::backtrace::Backtrace;

/// One frame of a captured stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackFrame {
    /// The symbol of the function.
    pub function: String,
    /// The source file, empty without debug information.
    pub file: String,
    /// The line in `file`, 0 when unknown.
    pub line: u32,
}

impl StackFrame {
    /// `file:line:function()` with the function reduced to the part after the last `/`.
    fn describe(&self) -> String {
        let function = self.function.rsplit_once('/').map_or(self.function.as_str(), |(_, tail)| tail);
        format!("{}:{}:{function}()", self.file, self.line)
    }
}

/// The frames of one captured stack, innermost first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StackTrace {
    frames: Vec<StackFrame>,
}

impl StackTrace {
    /// Captures the stack of the calling thread (also when `RUST_BACKTRACE` is unset).
    pub fn capture() -> Self {
        Self::parse(&Backtrace::force_capture().to_string())
    }

    /// Reads the text format of `std::backtrace::Backtrace`: `N: symbol` lines, each optionally followed by `at file:line:column`.
    pub fn parse(text: &str) -> Self {
        let mut frames: Vec<StackFrame> = Vec::new();
        let mut current: Option<String> = None;
        for line in text.lines().map(str::trim) {
            if let Some(location) = line.strip_prefix("at ") {
                Self::push_located(&mut frames, current.take(), location);
            } else if let Some((index, function)) = line.split_once(": ")
                && !index.is_empty()
                && index.chars().all(|character| character.is_ascii_digit())
            {
                frames.extend(current.replace(function.to_string()).map(|previous| StackFrame { function: previous, file: String::new(), line: 0 }));
            }
        }
        frames.extend(current.map(|function| StackFrame { function, file: String::new(), line: 0 }));
        StackTrace { frames }
    }

    // The frame of `function` (when one is open) at `location`.
    fn push_located(frames: &mut Vec<StackFrame>, function: Option<String>, location: &str) {
        if let Some(function) = function {
            let (file, line) = Self::split_location(location);
            frames.push(StackFrame { function, file, line });
        }
    }

    // `file:line:column` into the file and the line; a location without both stays unknown.
    fn split_location(location: &str) -> (String, u32) {
        match location.rsplitn(3, ':').collect::<Vec<&str>>().as_slice() {
            [_column, line, file] => ((*file).to_string(), line.parse().unwrap_or(0)),
            _ => (String::new(), 0),
        }
    }

    /// The frames, innermost first.
    pub fn frames(&self) -> &[StackFrame] {
        &self.frames
    }

    /// `file:line:function()` of the frame at `level`; empty when the stack is not that deep.
    pub fn source(&self, level: usize) -> String {
        self.frames.get(level).map(StackFrame::describe).unwrap_or_default()
    }

    /// The frames from `level` on as `file:line:function()` lines, up to the first frame without a file.
    pub fn trace(&self, level: usize) -> Vec<String> {
        self.frames.iter().skip(level).take_while(|frame| !frame.file.is_empty()).map(StackFrame::describe).collect()
    }
}

/// `file:line:function()` of the frame `level` of the stack of the calling thread (Go's `GetSource`); empty when the
/// stack is not that deep.
pub fn get_source(level: usize) -> String {
    StackTrace::capture().source(level)
}

#[cfg(test)]
#[path = "stack_trace_tests.rs"]
mod tests;
