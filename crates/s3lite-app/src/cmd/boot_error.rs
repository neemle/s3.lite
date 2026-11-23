//! Why the server could not start. Every stage of the boot that used to log a fatal error and end the process returns a
//! [`BootError`] instead; `server_main` reports the first one and returns the exit status, so the process ends in one place (the
//! binary) and every refusal of the boot is an ordinary value a test can look at.
#![warn(unused_must_use)]
use s3lite_api::internal::logger;
use anyhow::anyhow;
use s3lite_service_core::prelude::Error;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::sse::Type as _;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;

/// The reason the boot stopped.
#[derive(Debug)]
pub(crate) enum BootError {
    /// A configuration or environment error the operator has to fix: `message` says what was being set up.
    Fatal { message: String, source: Error },
    /// The command line has no drives: the help text of the command.
    Usage(String),
}

/// What a stage of the boot returns.
pub(crate) type BootResult<T> = std::result::Result<T, BootError>;

impl BootError {
    pub(crate) fn fatal(message: impl Into<String>, source: impl Into<Error>) -> BootError {
        BootError::Fatal { message: message.into(), source: source.into() }
    }

    /// Tells the operator: a fatal error is logged (the logger ends the process with status 1 through its exit function), a
    /// usage error prints the help of the command.
    pub(crate) fn report(&self) {
        match self {
            BootError::Fatal { message, source } => logger::fatal(source, "%s", &[message]),
            BootError::Usage(help) => print!("{help}"),
        }
    }
}

impl std::fmt::Display for BootError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BootError::Fatal { message, source } => write!(formatter, "{message}: {source}"),
            BootError::Usage(help) => formatter.write_str(help),
        }
    }
}

/// `result.or_boot_error("what was being set up")?`: an error of any stage becomes the fatal error of the boot.
pub(crate) trait OrBootError<T> {
    fn or_boot_error(self, message: &str) -> BootResult<T>;
}

impl<T, E: Into<Error>> OrBootError<T> for std::result::Result<T, E> {
    fn or_boot_error(self, message: &str) -> BootResult<T> {
        self.map_err(|error| BootError::fatal(message, error))
    }
}

#[cfg(test)]
mod tests;
