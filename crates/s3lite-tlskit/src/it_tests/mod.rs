//! Integration tests of s3lite-tlskit: public contract only. Fixtures (PEM, 10 years) are in `tests/fixtures`:
//! `root.pem` -> `inter.pem` -> `client.pem` (O=Acme, client authentication, SANs), a self-signed `serveronly.pem`
//! (server authentication only), and the Go TLS fixtures `ca1`/`ca2` with `valid`, `expired` and `ca2leaf`.
pub(crate) mod cert;
pub(crate) mod ciphers_config;
pub(crate) mod peer;

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::CertificateDer;

pub fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

pub fn der(name: &str) -> Vec<u8> {
    CertificateDer::from_pem_slice(&fixture(name)).unwrap().to_vec()
}
