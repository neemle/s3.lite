use std::borrow::Cow;

// ---------------------------------------------------------------------------------------------
// Shared error type for sentinel/API errors.

/// ApiError is an error returned by a KES/KMS server: an HTTP status and a message. Two values are the same
/// error when their messages are equal: the servers of different versions answer one condition with different
/// status codes, and `s3lite_errkit::has(err, &kes::ErrKeyNotFound)` has to find it in every case.
#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: i32,
    pub message: Cow<'static, str>,
}

impl PartialEq for ApiError {
    fn eq(&self, other: &ApiError) -> bool {
        self.message == other.message
    }
}

impl Eq for ApiError {}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ApiError {}

#[cfg(test)]
#[path = "api_error_tests.rs"]
mod api_error_tests;
