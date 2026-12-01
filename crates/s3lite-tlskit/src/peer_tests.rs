//! Unit tests of the peer side: what `summarize` reads out of a DER certificate, and what
//! `verify_client_chain` accepts and refuses for a client certificate.

use super::{summarize, verify_client_chain};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::CertificateDer;

fn fixture(name: &str) -> &'static [u8] {
    match name {
        "anyeku.pem" => include_bytes!("../tests/fixtures/anyeku.pem"),
        "ca1.pem" => include_bytes!("../tests/fixtures/ca1.pem"),
        "ca2leaf.crt" => include_bytes!("../tests/fixtures/ca2leaf.crt"),
        "client.pem" => include_bytes!("../tests/fixtures/client.pem"),
        "expired.crt" => include_bytes!("../tests/fixtures/expired.crt"),
        "inter.pem" => include_bytes!("../tests/fixtures/inter.pem"),
        "root.pem" => include_bytes!("../tests/fixtures/root.pem"),
        "serveronly.pem" => include_bytes!("../tests/fixtures/serveronly.pem"),
        "valid.crt" => include_bytes!("../tests/fixtures/valid.crt"),
        _ => panic!("unknown TLS test fixture: {name}"),
    }
}

fn der(name: &str) -> Vec<u8> {
    CertificateDer::from_pem_slice(fixture(name)).unwrap().to_vec()
}

#[test]
fn a_client_certificate_is_summarized() {
    let summary = summarize(&der("client.pem")).unwrap();
    assert_eq!(summary.subject_cn, "tester");
    assert_eq!(summary.subject_orgs, vec!["Acme".to_string()], "the O of the subject is kept beside its CN");
    assert_eq!(summary.issuer_cn, "tlskit-inter");
    assert!(!summary.is_ca);
    assert!(summary.client_auth_usage, "the extended key usage allows client authentication");
    assert_eq!(summary.dns_names, vec!["client.example".to_string()]);
    assert_eq!(summary.email_addresses, vec!["tester@example.com".to_string()]);
    assert_eq!(summary.uris, vec!["spiffe://example/tester".to_string()]);
    assert_eq!(summary.public_key_algorithm, "1.2.840.10045.2.1", "EC public key");
    assert_eq!(summary.signature_algorithm, "1.2.840.10045.4.3.2", "ECDSA with SHA-256");
    assert!(summary.not_before < summary.not_after);
    assert!(!summary.subject_raw.is_empty() && !summary.issuer_raw.is_empty());
    assert_ne!(summary.subject_raw, summary.issuer_raw, "issued by another name than it carries");
}

#[test]
fn the_ca_flag_and_the_extended_key_usage_are_read() {
    assert!(summarize(&der("root.pem")).unwrap().is_ca);
    assert!(summarize(&der("inter.pem")).unwrap().is_ca);
    assert!(!summarize(&der("client.pem")).unwrap().is_ca);
    assert!(!summarize(&der("serveronly.pem")).unwrap().client_auth_usage, "server authentication only");
    assert!(summarize(&der("valid.crt")).unwrap().client_auth_usage, "server and client authentication");
    assert!(summarize(&der("anyeku.pem")).unwrap().client_auth_usage, "any extended key usage allows it too");
    assert!(!summarize(&der("root.pem")).unwrap().client_auth_usage, "no extended key usage extension at all");
}

#[test]
fn a_certificate_without_a_subject_alternative_name_has_no_names() {
    let summary = summarize(&der("root.pem")).unwrap();
    assert!(summary.dns_names.is_empty() && summary.email_addresses.is_empty() && summary.uris.is_empty());
    assert_eq!(summary.subject_cn, "tlskit-root", "the subject is still read");
}

#[test]
fn a_certificate_that_is_not_der_or_has_trailing_bytes_is_rejected() {
    let error = summarize(&[1, 2, 3]).err().unwrap().to_string();
    assert!(error.starts_with("x509: malformed certificate"), "{error}");

    let mut trailing = der("client.pem");
    trailing.push(0);
    let error = summarize(&trailing).err().unwrap().to_string();
    assert_eq!(error, "x509: trailing data");
}

#[test]
fn a_chain_through_an_intermediate_verifies() {
    verify_client_chain(&[der("root.pem")], &der("client.pem"), &[der("inter.pem")]).unwrap();
    verify_client_chain(&[der("ca1.pem")], &der("valid.crt"), &[]).unwrap();
}

#[test]
fn a_chain_without_its_intermediate_or_root_is_rejected() {
    assert!(verify_client_chain(&[der("root.pem")], &der("client.pem"), &[]).is_err(), "missing intermediate");
    assert!(verify_client_chain(&[der("ca1.pem")], &der("client.pem"), &[der("inter.pem")]).is_err(), "other root");
    assert!(verify_client_chain(&[der("ca1.pem")], &der("ca2leaf.crt"), &[]).is_err(), "unknown authority");
    let error = verify_client_chain(&[], &der("client.pem"), &[der("inter.pem")]).err().unwrap().to_string();
    assert!(error.starts_with("x509: "), "no roots at all: {error}");
}

#[test]
fn an_expired_certificate_and_a_server_only_one_are_refused_as_client_certificates() {
    let error = verify_client_chain(&[der("ca1.pem")], &der("expired.crt"), &[]).err().unwrap().to_string();
    assert!(error.starts_with("x509: "), "outside its validity period: {error}");

    let server_only = der("serveronly.pem");
    let error = verify_client_chain(&[server_only.clone()], &server_only, &[]).err().unwrap().to_string();
    assert!(error.starts_with("x509: "), "the wrong key usage: {error}");
}