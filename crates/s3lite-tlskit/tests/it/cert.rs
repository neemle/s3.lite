//! `TlsCertificate` PEM loading and root stores.
use crate::{der, fixture};
use s3lite_tlskit::{verify_client_chain, TlsCertificate};

#[test]
fn a_pem_chain_and_key_load() {
    let c = TlsCertificate::from_pem(&fixture("valid.crt"), &fixture("valid.key")).unwrap();
    assert_eq!(c.certificate.len(), 1);
    assert_eq!(c.certificate[0].as_ref(), der("valid.crt").as_slice());
    assert!(c.private_key.is_some());
}

#[test]
fn a_chain_file_keeps_every_certificate_in_order() {
    let mut chain = fixture("client.pem");
    chain.extend(fixture("inter.pem"));
    let c = TlsCertificate::from_pem(&chain, &fixture("client.key")).unwrap();
    assert_eq!(c.certificate.len(), 2);
    assert_eq!(c.certificate[1].as_ref(), der("inter.pem").as_slice());
}

#[test]
fn missing_pem_parts_are_reported() {
    let e = TlsCertificate::from_pem(b"", &fixture("valid.key")).err().unwrap().to_string();
    assert!(e.contains("certificate PEM"), "{e}");
    let e = TlsCertificate::from_pem(&fixture("valid.crt"), b"").err().unwrap().to_string();
    assert!(e.contains("private key"), "{e}");
    let e = TlsCertificate::from_pem(b"-----BEGIN CERTIFICATE-----\n!!\n-----END CERTIFICATE-----\n", &fixture("valid.key"))
        .err()
        .unwrap()
        .to_string();
    assert!(e.contains("certificate PEM"), "{e}");
}

#[test]
fn unparsable_trust_anchors_are_skipped() {
    let junk = vec![1u8, 2, 3];
    verify_client_chain(&[junk.clone(), der("ca1.pem")], &der("valid.crt"), &[]).unwrap();
    assert!(verify_client_chain(&[junk], &der("valid.crt"), &[]).is_err(), "nothing but junk is no trust anchor at all");
}
