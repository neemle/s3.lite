//! Unit tests of the loaded certificate form: what a PEM chain and a key bundle become, and what a root
//! store keeps from a DER list.

use super::{TlsCertificate, root_store_from_der};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};

fn fixture(name: &str) -> &'static [u8] {
    match name {
        "ca1.pem" => include_bytes!("../tests/fixtures/ca1.pem"),
        "client.key" => include_bytes!("../tests/fixtures/client.key"),
        "client.pem" => include_bytes!("../tests/fixtures/client.pem"),
        "inter.pem" => include_bytes!("../tests/fixtures/inter.pem"),
        "valid.crt" => include_bytes!("../tests/fixtures/valid.crt"),
        "valid.key" => include_bytes!("../tests/fixtures/valid.key"),
        _ => panic!("unknown TLS test fixture: {name}"),
    }
}

fn der(name: &str) -> Vec<u8> {
    CertificateDer::from_pem_slice(fixture(name)).unwrap().to_vec()
}

fn key_der(name: &str) -> Vec<u8> {
    PrivateKeyDer::from_pem_slice(fixture(name)).unwrap().secret_der().to_vec()
}

#[test]
fn a_pem_pair_loads_the_certificate_and_the_key_as_der() {
    let loaded = TlsCertificate::from_pem(fixture("valid.crt"), fixture("valid.key")).unwrap();
    assert_eq!(loaded.certificate.len(), 1, "one certificate block is one chain entry");
    assert_eq!(loaded.certificate[0].as_ref(), der("valid.crt").as_slice());
    assert_eq!(loaded.private_key.unwrap().secret_der(), key_der("valid.key").as_slice());
}

#[test]
fn a_chain_file_keeps_every_certificate_in_order() {
    let mut chain = fixture("client.pem").to_vec();
    chain.extend_from_slice(fixture("inter.pem"));

    let loaded = TlsCertificate::from_pem(&chain, fixture("client.key")).unwrap();
    assert_eq!(loaded.certificate.len(), 2);
    assert_eq!(loaded.certificate[0].as_ref(), der("client.pem").as_slice(), "leaf first");
    assert_eq!(loaded.certificate[1].as_ref(), der("inter.pem").as_slice());
}

#[test]
fn a_key_bundle_uses_the_first_private_key() {
    let mut keys = fixture("client.key").to_vec();
    keys.push(b'\n');
    keys.extend_from_slice(fixture("valid.key"));

    let loaded = TlsCertificate::from_pem(fixture("client.pem"), &keys).unwrap().private_key.unwrap();
    assert_eq!(loaded.secret_der(), key_der("client.key").as_slice(), "the bundle starts with the client key");
    assert_ne!(loaded.secret_der(), key_der("valid.key").as_slice(), "the second key is a different one");
}

#[test]
fn an_input_without_a_certificate_is_reported() {
    let error = TlsCertificate::from_pem(b"", fixture("valid.key")).err().unwrap().to_string();
    assert!(error.contains("failed to find any certificate PEM data in certificate input"), "{error}");
}

#[test]
fn a_malformed_certificate_block_is_reported() {
    let broken = b"-----BEGIN CERTIFICATE-----\n!! not base64 !!\n-----END CERTIFICATE-----\n";
    let error = TlsCertificate::from_pem(broken, fixture("valid.key")).err().unwrap().to_string();
    assert!(error.contains("failed to parse certificate PEM data"), "{error}");
}

#[test]
fn an_input_without_a_private_key_is_reported() {
    let error = TlsCertificate::from_pem(fixture("valid.crt"), b"").err().unwrap().to_string();
    assert!(error.contains("failed to parse private key PEM data"), "{error}");
}

#[test]
fn unparsable_der_entries_are_left_out_of_the_root_store() {
    let junk = vec![1u8, 2, 3];
    let store = root_store_from_der(&[junk.clone(), der("ca1.pem")]);
    assert_eq!(store.len(), 1, "the junk entry is skipped, the real anchor stays");
    assert!(root_store_from_der(&[junk]).is_empty(), "nothing but junk is no trust anchor at all");
}