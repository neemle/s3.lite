//! `TlsCertificate` PEM loading and root stores.
use crate::it_tests::{der, fixture};
use crate::{verify_client_chain, TlsCertificate};

#[test]
fn a_pem_chain_and_key_load() {
    let pem = TlsCertificate::from_pem(&fixture("valid.crt"), &fixture("valid.key")).unwrap();
    assert_eq!(pem.certificate.len(), 1);
    assert_eq!(pem.certificate[0].as_ref(), der("valid.crt").as_slice());
    assert!(pem.private_key.is_some());
}

#[test]
fn a_chain_file_keeps_every_certificate_in_order() {
    let mut chain = fixture("client.pem");
    chain.extend(fixture("inter.pem"));
    let pem = TlsCertificate::from_pem(&chain, &fixture("client.key")).unwrap();
    assert_eq!(pem.certificate.len(), 2);
    assert_eq!(pem.certificate[1].as_ref(), der("inter.pem").as_slice());
}

#[test]
fn a_key_bundle_uses_the_first_private_key() {
    let certificate = fixture("client.pem");
    let mut keys = fixture("client.key");
    let expected = TlsCertificate::from_pem(&certificate, &keys).unwrap().private_key.unwrap();
    keys.push(b'\n');
    keys.extend(fixture("valid.key"));

    let loaded = TlsCertificate::from_pem(&certificate, &keys).unwrap().private_key.unwrap();
    assert!(loaded.secret_der() == expected.secret_der());
}

#[test]
fn missing_pem_parts_are_reported() {
    let error = TlsCertificate::from_pem(b"", &fixture("valid.key")).err().unwrap().to_string();
    assert!(error.contains("certificate PEM"), "{error}");
    let error = TlsCertificate::from_pem(&fixture("valid.crt"), b"").err().unwrap().to_string();
    assert!(error.contains("private key"), "{error}");
    let error = TlsCertificate::from_pem(b"-----BEGIN CERTIFICATE-----\n!!\n-----END CERTIFICATE-----\n", &fixture("valid.key"))
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("certificate PEM"), "{error}");
}

#[test]
fn unparsable_trust_anchors_are_skipped() {
    let junk = vec![1u8, 2, 3];
    verify_client_chain(&[junk.clone(), der("ca1.pem")], &der("valid.crt"), &[]).unwrap();
    assert!(verify_client_chain(&[junk], &der("valid.crt"), &[]).is_err(), "nothing but junk is no trust anchor at all");
}
