//! PORT OF go-src/internal/crypto/crypto.go (72 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::sio;

// crypto/tls cipher suite IDs (Go: tls.TLS_*)
mod tls {
    pub const TLS_CHACHA20_POLY1305_SHA256: u16 = 0x1303;
    pub const TLS_AES_128_GCM_SHA256: u16 = 0x1301;
    pub const TLS_AES_256_GCM_SHA384: u16 = 0x1302;
    pub const TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305: u16 = 0xcca8;
    pub const TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305: u16 = 0xcca9;
    pub const TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256: u16 = 0xcca8;
    pub const TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256: u16 = 0xcca9;
    pub const TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256: u16 = 0xc02f;
    pub const TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256: u16 = 0xc02b;
    pub const TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384: u16 = 0xc030;
    pub const TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384: u16 = 0xc02c;
    pub const TLS_ECDHE_RSA_WITH_AES_128_CBC_SHA: u16 = 0xc013;
    pub const TLS_ECDHE_ECDSA_WITH_AES_128_CBC_SHA: u16 = 0xc009;
    pub const TLS_ECDHE_RSA_WITH_AES_256_CBC_SHA: u16 = 0xc014;
    pub const TLS_ECDHE_ECDSA_WITH_AES_256_CBC_SHA: u16 = 0xc00a;
    pub const TLS_RSA_WITH_AES_128_GCM_SHA256: u16 = 0x009c;
    pub const TLS_RSA_WITH_AES_256_GCM_SHA384: u16 = 0x009d;
    pub const TLS_RSA_WITH_AES_128_CBC_SHA: u16 = 0x002f;
    pub const TLS_RSA_WITH_AES_256_CBC_SHA: u16 = 0x0035;
}

// DARECiphers returns a list of supported cipher suites
// for the DARE object encryption.
pub fn DARECiphers() -> Vec<u8> {
    vec![sio::AES_GCM, sio::CHACHA20_POLY1305]
}

// TLSCiphers returns a list of supported TLS transport
// cipher suite IDs.
pub fn TLSCiphers() -> Vec<u16> {
    vec![
        tls::TLS_CHACHA20_POLY1305_SHA256, // TLS 1.3
        tls::TLS_AES_128_GCM_SHA256,
        tls::TLS_AES_256_GCM_SHA384,
        tls::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305, // TLS 1.2
        tls::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305,
        tls::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256,
        tls::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256,
        tls::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384,
        tls::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384,
    ]
}

// TLSCiphersBackwardCompatible returns a list of supported
// TLS transport cipher suite IDs.
//
// In contrast to TLSCiphers, the list contains additional
// ciphers for backward compatibility. In particular, AES-CBC
// and non-ECDHE ciphers.
pub fn TLSCiphersBackwardCompatible() -> Vec<u16> {
    vec![
        tls::TLS_CHACHA20_POLY1305_SHA256, // TLS 1.3
        tls::TLS_AES_128_GCM_SHA256,
        tls::TLS_AES_256_GCM_SHA384,
        tls::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256, // TLS 1.2 ECDHE GCM / POLY1305
        tls::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256,
        tls::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256,
        tls::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256,
        tls::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384,
        tls::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384,
        tls::TLS_ECDHE_RSA_WITH_AES_128_CBC_SHA, // TLS 1.2 ECDHE CBC
        tls::TLS_ECDHE_ECDSA_WITH_AES_128_CBC_SHA,
        tls::TLS_ECDHE_RSA_WITH_AES_256_CBC_SHA,
        tls::TLS_ECDHE_ECDSA_WITH_AES_256_CBC_SHA,
        tls::TLS_RSA_WITH_AES_128_GCM_SHA256, // TLS 1.2 non-ECDHE
        tls::TLS_RSA_WITH_AES_256_GCM_SHA384,
        tls::TLS_RSA_WITH_AES_128_CBC_SHA,
        tls::TLS_RSA_WITH_AES_256_CBC_SHA,
    ]
}
