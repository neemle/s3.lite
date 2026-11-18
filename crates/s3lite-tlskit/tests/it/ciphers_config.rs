//! Cipher suite lists and the config defaults.
use s3lite_tlskit::{ClientAuth, ServerTlsConfig, TlsConfig, TlsVersion, tls_ciphers, tls_ciphers_backward_compatible};

#[test]
fn the_strict_list_is_modern_first() {
    let strict = tls_ciphers();
    assert_eq!(strict.len(), 9);
    // TLS 1.3: ChaCha20-Poly1305, AES-128-GCM, AES-256-GCM
    assert_eq!(&strict[..3], &[0x1303, 0x1301, 0x1302]);
    assert!(!strict.contains(&0x002f), "no RSA key exchange and no CBC");
}

#[test]
fn the_compatible_list_extends_the_strict_one() {
    let strict = tls_ciphers();
    let compat = tls_ciphers_backward_compatible();
    assert_eq!(compat.len(), 17);
    assert_eq!(&compat[..9], strict.as_slice());
    assert!(compat.contains(&0x002f) && compat.contains(&0x0035), "RSA key exchange with CBC");
    let mut sorted = compat.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), compat.len(), "no duplicates");
}

#[test]
fn configs_default_to_the_safe_side() {
    let s = ServerTlsConfig::default();
    assert_eq!(s.client_auth, ClientAuth::None);
    assert_eq!(s.min_version, TlsVersion::Tls12);
    assert!(TlsVersion::Tls12 < TlsVersion::Tls13);
    assert!(s.certificate.is_none() && s.get_certificate.is_none());
    assert!(format!("{s:?}").contains("client_auth: None"));
    let c = TlsConfig::default();
    assert!(!c.insecure_skip_verify && c.root_c_as.is_none() && c.client_session_cache == 0);
    assert!(format!("{c:?}").contains("InsecureSkipVerify: false"));
}
