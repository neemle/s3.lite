//! Unit tests of the server cipher lists: the strict the reference list, the backward-compatible
//! extension of it, and the IANA ids each suite is named by on the wire.

use super::{tls_ciphers, tls_ciphers_backward_compatible};

#[test]
fn the_strict_list_is_modern_first_and_has_no_rsa_key_exchange() {
    assert_eq!(
        tls_ciphers(),
        vec![
            0x1303, 0x1301, 0x1302, // TLS 1.3: ChaCha20-Poly1305, AES-128-GCM, AES-256-GCM
            0xcca8, 0xcca9, // ECDHE ChaCha20-Poly1305, RSA then ECDSA
            0xc02f, 0xc02b, // ECDHE AES-128-GCM, RSA then ECDSA
            0xc030, 0xc02c, // ECDHE AES-256-GCM, RSA then ECDSA
        ],
        "the nine suites of the reference cipher list, in its order"
    );
    assert!(!tls_ciphers().contains(&0x002f), "no RSA key exchange with CBC");
    assert!(!tls_ciphers().contains(&0x0035), "no RSA key exchange with CBC");
}

#[test]
fn the_compatible_list_extends_the_strict_one_with_cbc_and_rsa() {
    let strict = tls_ciphers();
    let compatible = tls_ciphers_backward_compatible();
    assert_eq!(&compatible[..strict.len()], strict.as_slice(), "the strict list comes first, unchanged");
    assert_eq!(
        &compatible[strict.len()..],
        [0xc013, 0xc009, 0xc014, 0xc00a, // ECDHE AES-CBC: RSA-128, ECDSA-128, RSA-256, ECDSA-256
            0x009c, 0x009d, 0x002f, 0x0035],
        "the eight backward-compatible suites of the reference backward-compatible cipher list"
    );
    assert_eq!(compatible.len(), 17);

    let mut sorted = compatible.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), compatible.len(), "no suite is listed twice");
}