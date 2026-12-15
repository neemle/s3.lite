//! The process-wide crypto provider and the certificate fields the fixtures of `it` do not reach. A binary of its own,
//! so that no other test has installed a provider before.
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::CertificateDer;
use s3lite_tlskit::{install_default_crypto_provider, summarize};

#[test]
fn the_provider_is_installed_once_and_a_second_call_keeps_it() {
    assert!(CryptoProvider::get_default().is_none(), "nothing installed one before");
    install_default_crypto_provider();
    let installed = CryptoProvider::get_default().expect("a provider after the installation");
    install_default_crypto_provider();
    assert!(std::sync::Arc::ptr_eq(installed, CryptoProvider::get_default().unwrap()));
}

#[test]
fn an_ip_alternative_name_is_not_listed_with_the_dns_names() {
    let pem = include_bytes!("fixtures/valid.crt");
    let summary = summarize(&CertificateDer::from_pem_slice(pem).unwrap()).unwrap();
    assert_eq!(summary.dns_names, ["localhost", "node1", "node2", "node3", "node4"]);
    assert!(summary.email_addresses.is_empty() && summary.uris.is_empty(), "127.0.0.1 is neither");
}
