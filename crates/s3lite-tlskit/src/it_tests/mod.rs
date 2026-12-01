//! Integration tests of s3lite-tlskit: public contract only. Fixtures (PEM, 10 years) are in `tests/fixtures`:
//! `root.pem` -> `inter.pem` -> `client.pem` (O=Acme, client authentication, SANs), a self-signed `serveronly.pem`
//! (server authentication only), and the Go TLS fixtures `ca1`/`ca2` with `valid`, `expired` and `ca2leaf`.
pub(crate) mod cert;
pub(crate) mod ciphers_config;
pub(crate) mod peer;

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::CertificateDer;

pub fn fixture(name: &str) -> Vec<u8> {
    let bytes: &'static [u8] = match name {
        "anyeku.pem" => include_bytes!("../../tests/fixtures/anyeku.pem"),
        "ca1.pem" => include_bytes!("../../tests/fixtures/ca1.pem"),
        "ca2leaf.crt" => include_bytes!("../../tests/fixtures/ca2leaf.crt"),
        "client.key" => include_bytes!("../../tests/fixtures/client.key"),
        "client.pem" => include_bytes!("../../tests/fixtures/client.pem"),
        "expired.crt" => include_bytes!("../../tests/fixtures/expired.crt"),
        "inter.pem" => include_bytes!("../../tests/fixtures/inter.pem"),
        "root.pem" => include_bytes!("../../tests/fixtures/root.pem"),
        "serveronly.pem" => include_bytes!("../../tests/fixtures/serveronly.pem"),
        "valid.crt" => include_bytes!("../../tests/fixtures/valid.crt"),
        "valid.key" => include_bytes!("../../tests/fixtures/valid.key"),
        _ => panic!("unknown TLS test fixture: {name}"),
    };
    bytes.to_vec()
}

pub fn der(name: &str) -> Vec<u8> {
    CertificateDer::from_pem_slice(&fixture(name)).unwrap().to_vec()
}
