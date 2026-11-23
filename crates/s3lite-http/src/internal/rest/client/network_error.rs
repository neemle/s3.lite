use crate::prelude::Error;

/// NetworkError - error type in case of errors related to http/transport
/// for ex. connection refused, connection reset, dns resolution failure etc.
/// All errors returned by storage-rest-server (ex StorageError::FileNotFound, StorageError::DiskNotFound) are not considered to be network errors.
#[derive(Debug)]
pub struct NetworkError {
    pub err: Error,
}

impl NetworkError {
pub fn error(&self) -> String {
        self.err.to_string()
    }

/// Unwrap returns the error wrapped in NetworkError.
    pub fn unwrap(&self) -> &Error {
        &self.err
    }
}

impl std::fmt::Display for NetworkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.err)
    }
}

impl std::error::Error for NetworkError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.err.as_ref())
    }
}
