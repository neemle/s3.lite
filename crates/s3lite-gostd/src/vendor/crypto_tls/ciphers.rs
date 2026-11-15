//! Cipher suite lists of the server (Go `internal/crypto.TLSCiphers` / `TLSCiphersBackwardCompatible`). They are
//! plain lists of `crypto/tls` cipher suite IDs, so they live next to the constants of this shim and every crate that
//! builds a `tls.Config` (etcd, idp, the HTTP transports, the grid) can use them without depending on the crypto crate.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;

/// TLSCiphers returns a list of supported TLS transport cipher suite IDs.
pub fn TLSCiphers() -> Vec<u16> {
    vec![
        TLS_CHACHA20_POLY1305_SHA256, // TLS 1.3
        TLS_AES_128_GCM_SHA256,
        TLS_AES_256_GCM_SHA384,
        TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305, // TLS 1.2
        TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305,
        TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256,
        TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256,
        TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384,
        TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384,
    ]
}

/// TLSCiphersBackwardCompatible returns a list of supported TLS transport cipher suite IDs.
///
/// In contrast to TLSCiphers, the list contains additional ciphers for backward compatibility. In particular,
/// AES-CBC and non-ECDHE ciphers.
pub fn TLSCiphersBackwardCompatible() -> Vec<u16> {
    vec![
        TLS_CHACHA20_POLY1305_SHA256, // TLS 1.3
        TLS_AES_128_GCM_SHA256,
        TLS_AES_256_GCM_SHA384,
        TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256, // TLS 1.2 ECDHE GCM / POLY1305
        TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256,
        TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256,
        TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256,
        TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384,
        TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384,
        TLS_ECDHE_RSA_WITH_AES_128_CBC_SHA, // TLS 1.2 ECDHE CBC
        TLS_ECDHE_ECDSA_WITH_AES_128_CBC_SHA,
        TLS_ECDHE_RSA_WITH_AES_256_CBC_SHA,
        TLS_ECDHE_ECDSA_WITH_AES_256_CBC_SHA,
        TLS_RSA_WITH_AES_128_GCM_SHA256, // TLS 1.2 non-ECDHE
        TLS_RSA_WITH_AES_256_GCM_SHA384,
        TLS_RSA_WITH_AES_128_CBC_SHA,
        TLS_RSA_WITH_AES_256_CBC_SHA,
    ]
}
