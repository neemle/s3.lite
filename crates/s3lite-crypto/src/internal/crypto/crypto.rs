//! PORT OF go-src/internal/crypto/crypto.go (72 lines)
#![warn(unused_must_use)]
use crate::sio;

// DARECiphers returns a list of supported cipher suites
// for the DARE object encryption.
pub fn dare_ciphers() -> Vec<u8> {
    vec![sio::AES_GCM, sio::CHACHA20_POLY1305]
}

// TLSCiphers / TLSCiphersBackwardCompatible: plain lists of TLS cipher suite IDs. They live in `s3lite-tlskit` so that
// etcd, idp and the HTTP transports can import them without this crate.
pub use s3lite_tlskit::{tls_ciphers, tls_ciphers_backward_compatible};
