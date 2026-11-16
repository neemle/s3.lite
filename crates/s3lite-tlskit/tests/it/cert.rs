//! `TlsCertificate` PEM loading and root stores.
use crate::{der, fixture};
use s3lite_tlskit::{root_store_from_der, TlsCertificate};

#[test]
fn a_pem_chain_and_key_load() {
    let c = TlsCertificate::from_pem(&fixture("valid.crt"), &fixture("valid.key")).unwrap();
    assert_eq!(c.Certificate.len(), 1);
    assert_eq!(c.Certificate[0].as_ref(), der("valid.crt").as_slice());
    assert!(c.PrivateKey.is_some());
}

#[test]
fn a_chain_file_keeps_every_certificate_in_order() {
    let mut chain = fixture("client.pem");
    chain.extend(fixture("inter.pem"));
    let c = TlsCertificate::from_pem(&chain, &fixture("client.key")).unwrap();
    assert_eq!(c.Certificate.len(), 2);
    assert_eq!(c.Certificate[1].as_ref(), der("inter.pem").as_slice());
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
fn pem_files_are_read_from_disk() {
    let dir = format!("{}/tests/fixtures", env!("CARGO_MANIFEST_DIR"));
    let c = TlsCertificate::from_pem_files(&format!("{dir}/valid.crt"), &format!("{dir}/valid.key")).unwrap();
    assert_eq!(c.Certificate.len(), 1);
    assert!(TlsCertificate::from_pem_files(&format!("{dir}/absent.crt"), &format!("{dir}/valid.key")).is_err());
}

#[test]
fn a_root_store_skips_unparsable_entries() {
    let junk = vec![1u8, 2, 3];
    let store = root_store_from_der([&junk, &der("root.pem"), &der("ca1.pem")]);
    assert_eq!(store.roots.len(), 2);
    assert!(root_store_from_der(std::iter::empty()).is_empty());
}
