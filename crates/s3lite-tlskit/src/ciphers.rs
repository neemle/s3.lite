//! The server's cipher suite lists (Go `internal/crypto.TLSCiphers*`) as IANA ids of `rustls::CipherSuite`.
use rustls::CipherSuite as S;

fn ids(list: &[S]) -> Vec<u16> {
    list.iter().map(|s| u16::from(*s)).collect()
}

/// TLSCiphers returns a list of supported TLS transport cipher suite IDs.
pub fn tls_ciphers() -> Vec<u16> {
    ids(&[
        S::TLS13_CHACHA20_POLY1305_SHA256,
        S::TLS13_AES_128_GCM_SHA256,
        S::TLS13_AES_256_GCM_SHA384,
        S::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256,
        S::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256,
        S::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256,
        S::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256,
        S::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384,
        S::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384,
    ])
}

/// TLSCiphersBackwardCompatible returns a list of supported TLS transport cipher suite IDs.
///
/// In contrast to TLSCiphers, the list contains additional ciphers for backward compatibility. In particular,
/// AES-CBC and non-ECDHE ciphers.
pub fn tls_ciphers_backward_compatible() -> Vec<u16> {
    let mut list = tls_ciphers();
    list.extend(ids(&[
        S::TLS_ECDHE_RSA_WITH_AES_128_CBC_SHA,
        S::TLS_ECDHE_ECDSA_WITH_AES_128_CBC_SHA,
        S::TLS_ECDHE_RSA_WITH_AES_256_CBC_SHA,
        S::TLS_ECDHE_ECDSA_WITH_AES_256_CBC_SHA,
        S::TLS_RSA_WITH_AES_128_GCM_SHA256,
        S::TLS_RSA_WITH_AES_256_GCM_SHA384,
        S::TLS_RSA_WITH_AES_128_CBC_SHA,
        S::TLS_RSA_WITH_AES_256_CBC_SHA,
    ]));
    list
}
