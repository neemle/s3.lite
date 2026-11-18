//! PORT OF go-src/internal/bucket/replication/error.go (45 lines)
#![warn(unused_must_use)]

/// Error is the generic type for any error happening during tag
/// parsing.
#[derive(Debug)]
pub struct Error {
    pub err: Option<anyhow::Error>,
}

/// Errorf - formats according to a format specifier and returns
/// the string as a value that satisfies error of type tagging.Error
pub fn errorf(message: String) -> anyhow::Error {
    // TODO(port): Go takes (format, a...); callers pass an already formatted String
    anyhow::Error::new(Error { err: Some(anyhow::anyhow!("{}", message)) })
}

/// Rust helper: sentinel errors are `LazyLock<anyhow::Error>`; anyhow::Error is not Clone,
/// so return a fresh copy with the same message.
pub(crate) fn err_clone(error: &impl std::fmt::Display) -> anyhow::Error {
    anyhow::Error::new(Error { err: Some(anyhow::anyhow!("{}", error)) })
}

// Typed errors travel through `&Error` -> `Error` copies (toAPIErrorCode): copy by message.
impl Clone for Error {
    fn clone(&self) -> Self {
        Error { err: self.err.as_ref().map(|error| anyhow::anyhow!("{}", error)) }
    }
}

impl Error {
    /// Unwrap the internal error.
    pub fn unwrap(&self) -> Option<&anyhow::Error> {
        self.err.as_ref()
    }

    /// Error 'error' compatible method.
    pub fn error(&self) -> String {
        self.err.as_ref().map_or_else(
            || "replication: cause <nil>".to_string(),
            std::string::ToString::to_string,
        )
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}

impl std::error::Error for Error {}
