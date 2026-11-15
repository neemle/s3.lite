//! PORT OF go-src/internal/crypto/crypto.go (72 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::sio;

// DARECiphers returns a list of supported cipher suites
// for the DARE object encryption.
pub fn DARECiphers() -> Vec<u8> {
    vec![sio::AES_GCM, sio::CHACHA20_POLY1305]
}

// TLSCiphers / TLSCiphersBackwardCompatible: plain lists of crypto/tls cipher suite IDs. They live in the Go
// `crypto/tls` shim (gostd) so that etcd, idp and the HTTP transports can import them without this crate.
pub use s3lite_gostd::vendor::crypto_tls::{TLSCiphers, TLSCiphersBackwardCompatible};
