//! PORT OF go-src/internal/crypto/auto-encryption.go (40 lines)
#![warn(unused_must_use)]
use crate::internal::config;
use crate::pkg::env;

// EnvKMSAutoEncryption is the environment variable used to en/disable
// SSE-S3 auto-encryption. SSE-S3 auto-encryption, if enabled,
// requires a valid KMS configuration and turns any non-SSE-C
// request into an SSE-S3 request.
// If present EnvAutoEncryption must be either "on" or "off".
pub const ENV_KMS_AUTO_ENCRYPTION: &str = "S3LITE_KMS_AUTO_ENCRYPTION";

// LookupAutoEncryption returns true if and only if
// the S3LITE_KMS_AUTO_ENCRYPTION env. variable is
// set to "on".
pub fn lookup_auto_encryption() -> bool {
    
    config::parse_bool(&env::get_value(ENV_KMS_AUTO_ENCRYPTION, config::ENABLE_OFF)).unwrap_or(false)
}

#[cfg(test)]
#[path = "auto_encryption_tests.rs"]
mod auto_encryption_tests;
