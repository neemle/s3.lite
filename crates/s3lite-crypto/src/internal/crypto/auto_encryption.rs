//! PORT OF go-src/internal/crypto/auto-encryption.go (40 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;
use crate::pkg::env;

// EnvKMSAutoEncryption is the environment variable used to en/disable
// SSE-S3 auto-encryption. SSE-S3 auto-encryption, if enabled,
// requires a valid KMS configuration and turns any non-SSE-C
// request into an SSE-S3 request.
// If present EnvAutoEncryption must be either "on" or "off".
pub const EnvKMSAutoEncryption: &str = "S3LITE_KMS_AUTO_ENCRYPTION";

// LookupAutoEncryption returns true if and only if
// the S3LITE_KMS_AUTO_ENCRYPTION env. variable is
// set to "on".
pub fn LookupAutoEncryption() -> bool {
    let auto = config::ParseBool(&env::Get(EnvKMSAutoEncryption, config::EnableOff)).unwrap_or(false);
    auto
}
