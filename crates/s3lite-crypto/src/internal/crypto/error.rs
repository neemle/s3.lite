//! PORT OF go-src/internal/crypto/error.go (102 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use once_cell::sync::Lazy;

// Error is the generic type for any error happening during decrypting
// an object. It indicates that the object itself or its metadata was
// modified accidentally or maliciously.
#[derive(Clone, Debug, Default)]
pub struct Error {
    msg: String,
    cause: Option<Arc<dyn std::error::Error + Send + Sync>>,
}

// Errorf - formats according to a format specifier and returns
// the string as a value that satisfies error of type crypto.Error
// (Go takes a format + args; here the caller passes the already formatted string.)
pub fn Errorf(msg: String) -> Error {
    let mut ee = Error::default();
    ee.msg = msg;
    ee.cause = None;
    ee
}

// Errorf variant for the `%w` case: wraps `cause` (errors.Unwrap(fmt.Errorf("...%w", cause))).
pub fn ErrorfW(msg: String, cause: anyhow::Error) -> Error {
    let mut ee = Error::default();
    ee.msg = msg;
    let b: Box<dyn std::error::Error + Send + Sync> = cause.into();
    ee.cause = Some(Arc::from(b));
    ee
}

impl Error {
    // Unwrap the internal error.
    pub fn Unwrap(&self) -> Option<Arc<dyn std::error::Error + Send + Sync>> {
        self.cause.clone()
    }

    /// A fresh `anyhow::Error` carrying this crypto error (the `SentinelErr::clone_err` twin).
    pub fn clone_err(&self) -> anyhow::Error {
        anyhow::Error::new(self.clone())
    }

    // Error 'error' compatible method.
    pub fn Error(&self) -> String {
        if self.msg == "" {
            return "crypto: cause <nil>".to_string();
        }
        self.msg.clone()
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.cause {
            Some(c) => Some(c.as_ref() as &(dyn std::error::Error + 'static)),
            None => None,
        }
    }
}

impl PartialEq for Error {
    fn eq(&self, other: &Self) -> bool {
        self.msg == other.msg
    }
}

// Server side encryption request and metadata failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum SseError {
    /// ErrInvalidEncryptionMethod indicates that the specified SSE encryption method
    /// is not supported.
    #[error("The encryption method is not supported")]
    InvalidEncryptionMethod,
    /// ErrInvalidCustomerAlgorithm indicates that the specified SSE-C algorithm
    /// is not supported.
    #[error("The SSE-C algorithm is not supported")]
    InvalidCustomerAlgorithm,
    /// ErrMissingCustomerKey indicates that the HTTP headers contains no SSE-C client key.
    #[error("The SSE-C request is missing the customer key")]
    MissingCustomerKey,
    /// ErrMissingCustomerKeyMD5 indicates that the HTTP headers contains no SSE-C client key
    /// MD5 checksum.
    #[error("The SSE-C request is missing the customer key MD5")]
    MissingCustomerKeyMD5,
    /// ErrInvalidCustomerKey indicates that the SSE-C client key is not valid - e.g. not a
    /// base64-encoded string or not 256 bits long.
    #[error("The SSE-C client key is invalid")]
    InvalidCustomerKey,
    /// ErrSecretKeyMismatch indicates that the provided secret key (SSE-C client key / SSE-S3 KMS key)
    /// does not match the secret key used during encrypting the object.
    #[error("The secret key does not match the secret key used during upload")]
    SecretKeyMismatch,
    /// ErrCustomerKeyMD5Mismatch indicates that the SSE-C key MD5 does not match the
    /// computed MD5 sum. This means that the client provided either the wrong key for
    /// a certain MD5 checksum or the wrong MD5 for a certain key.
    #[error("The provided SSE-C key MD5 does not match the computed MD5 of the SSE-C key")]
    CustomerKeyMD5Mismatch,
    /// ErrIncompatibleEncryptionMethod indicates that both SSE-C headers and SSE-S3 headers were specified, and are incompatible
    /// The client needs to remove the SSE-S3 header or the SSE-C headers
    #[error("Server side encryption specified with both SSE-C and SSE-S3 headers")]
    IncompatibleEncryptionMethod,
    /// ErrIncompatibleEncryptionWithCompression indicates that both data compression and SSE-C not allowed at the same time
    #[error("Server side encryption specified with SSE-C with compression not allowed")]
    IncompatibleEncryptionWithCompression,
    /// ErrInvalidEncryptionKeyID returns error when KMS key id contains invalid characters
    #[error("KMS KeyID contains unsupported characters")]
    InvalidEncryptionKeyID,
    #[error("The object metadata is missing the internal encryption IV")]
    MissingInternalIV,
    #[error("The object metadata is missing the internal seal algorithm")]
    MissingInternalSealAlgorithm,
    #[error("The internal encryption IV is malformed")]
    InvalidInternalIV,
    #[error("The internal seal algorithm is invalid and not supported")]
    InvalidInternalSealAlgorithm,
    /// errOutOfEntropy indicates that the a source of randomness (PRNG) wasn't able
    /// to produce enough random data. This is fatal error and should cause a panic.
    #[error("Unable to read enough randomness from the system")]
    OutOfEntropy,
}
