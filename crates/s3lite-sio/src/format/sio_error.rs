use crate::prelude::Result;
use aes_gcm::aead::{Aead, KeyInit, Payload};

// ---------------------------------------------------------------------------------------------
// Errors

/// Error is the error type of this package. Compare with the statics below via `==` / `to_string()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SioError(pub &'static str);

impl std::fmt::Display for SioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for SioError {}
