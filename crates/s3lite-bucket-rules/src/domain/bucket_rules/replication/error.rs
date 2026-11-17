//! PORT OF go-src/internal/bucket/replication/error.go (45 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

/// Error is the generic type for any error happening during tag
/// parsing.
#[derive(Debug)]
pub struct Error {
    pub err: Option<anyhow::Error>,
}

/// Errorf - formats according to a format specifier and returns
/// the string as a value that satisfies error of type tagging.Error
pub fn Errorf(msg: String) -> anyhow::Error {
    // TODO(port): Go takes (format, a...); callers pass an already formatted String
    anyhow::Error::new(Error { err: Some(anyhow::anyhow!("{}", msg)) })
}

/// Rust helper: sentinel errors are `LazyLock<anyhow::Error>`; anyhow::Error is not Clone,
/// so return a fresh copy with the same message.
pub fn errClone(e: &impl std::fmt::Display) -> anyhow::Error {
    anyhow::Error::new(Error { err: Some(anyhow::anyhow!("{}", e)) })
}

// Typed errors travel through `&Error` -> `Error` copies (toAPIErrorCode): copy by message.
impl Clone for Error {
    fn clone(&self) -> Self {
        Error { err: self.err.as_ref().map(|e| anyhow::anyhow!("{}", e)) }
    }
}

impl Error {
    /// Unwrap the internal error.
    pub fn Unwrap(&self) -> Option<&anyhow::Error> {
        self.err.as_ref()
    }

    /// Error 'error' compatible method.
    pub fn Error(&self) -> String {
        match &self.err {
            None => "replication: cause <nil>".to_string(),
            Some(e) => e.to_string(),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}

impl std::error::Error for Error {}
