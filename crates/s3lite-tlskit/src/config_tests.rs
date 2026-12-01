//! Unit tests of the TLS configuration types: what a server and a client configuration default to, what
//! their Debug form reveals, and the certificate callbacks the HTTP stack calls for a connection.

use super::{ClientAuth, ClientHelloInfo, GetCertificateFunc, ServerTlsConfig, TlsConfig, TlsVersion};
use crate::{TlsCertificate, tls_ciphers};
use std::sync::Arc;

fn certificate(kind: &str) -> Arc<TlsCertificate> {
    let pair: (&'static [u8], &'static [u8]) = match kind {
        "node" => (include_bytes!("../tests/fixtures/valid.crt"), include_bytes!("../tests/fixtures/valid.key")),
        "client" => (include_bytes!("../tests/fixtures/client.pem"), include_bytes!("../tests/fixtures/client.key")),
        _ => panic!("unknown TLS test fixture: {kind}"),
    };
    Arc::new(TlsCertificate::from_pem(pair.0, pair.1).unwrap())
}

#[test]
fn a_server_config_defaults_to_no_client_certificate_and_tls_12() {
    let config = ServerTlsConfig::default();
    assert_eq!(config.client_auth, ClientAuth::None, "no client certificate is asked for by default");
    assert_eq!(config.min_version, TlsVersion::Tls12);
    assert!(TlsVersion::Tls12 < TlsVersion::Tls13, "the version order is the wire order");
    assert!(config.certificate.is_none() && config.get_certificate.is_none(), "neither certificate source is set");
    assert!(config.client_cas.is_none() && config.cipher_suites.is_empty() && config.alpn_protocols.is_empty());
}

#[test]
fn the_server_debug_names_the_policy_and_not_the_key_material() {
    let config = ServerTlsConfig {
        certificate: Some(certificate("node")),
        client_auth: ClientAuth::RequireAndVerify,
        min_version: TlsVersion::Tls13,
        alpn_protocols: vec!["h2".to_string(), "http/1.1".to_string()],
        cipher_suites: tls_ciphers(),
        ..ServerTlsConfig::default()
    };
    let text = format!("{config:?}");
    assert!(text.contains("client_auth: RequireAndVerify"), "{text}");
    assert!(text.contains("min_version: Tls13"), "{text}");
    assert!(text.contains("alpn_protocols: [\"h2\", \"http/1.1\"]"), "{text}");
    assert!(!text.contains("private_key") && !text.contains("certificate:"), "the key material is never printed: {text}");
}

#[test]
fn a_server_can_answer_a_client_hello_with_a_certificate() {
    let by_hello: GetCertificateFunc = Arc::new(|hello: &ClientHelloInfo| match hello.server_name.as_str() {
        "node.example" => Ok(certificate("node")),
        _ => Ok(certificate("client")),
    });

    let hello = ClientHelloInfo { server_name: "node.example".to_string(), local_addr: "10.0.0.1:9000".to_string() };
    let named = by_hello(&hello).unwrap();
    let default = by_hello(&ClientHelloInfo::default()).unwrap();
    assert_ne!(named.certificate[0].as_ref(), default.certificate[0].as_ref(), "the hello selects the certificate");
    assert!(named.private_key.is_some(), "the chosen certificate can serve the handshake");

    let empty = ClientHelloInfo::default();
    assert!(empty.server_name.is_empty() && empty.local_addr.is_empty(), "a hello without SNI or a local name");
}

#[test]
fn a_client_config_defaults_to_the_system_roots_and_no_session_cache() {
    let config = TlsConfig::default();
    assert!(!config.insecure_skip_verify);
    assert!(config.root_c_as.is_none(), "None means the system roots");
    assert!(config.get_client_certificate.is_none() && config.cipher_suites.is_empty());
    assert_eq!(config.client_session_cache, 0, "the session cache is off by default");
    assert_eq!(format!("{config:?}"), "TlsConfig { InsecureSkipVerify: false, .. }");
}

#[test]
fn the_client_debug_shows_only_the_insecure_flag() {
    let config = TlsConfig {
        root_c_as: Some(crate::RootCertStore::empty()),
        cipher_suites: tls_ciphers(),
        client_session_cache: 64,
        insecure_skip_verify: true,
        get_client_certificate: Some(std::sync::Arc::new(|| Ok(certificate("client")))),
    };
    assert_eq!(format!("{config:?}"), "TlsConfig { InsecureSkipVerify: true, .. }");
}