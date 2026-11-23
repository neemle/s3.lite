use std::fmt::Write as _;

/// ScanErr - why the scanner stopped.
#[derive(Debug)]
pub enum ScanErr {
    /// the input ended inside a value
    Eof,
    /// a SyntaxError message
    Syntax(String),
}
