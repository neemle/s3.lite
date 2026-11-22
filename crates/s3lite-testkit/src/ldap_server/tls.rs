//! Test PKI: the throw-away CA and leaf (SAN 127.0.0.1 and localhost) of `fixtures/tls`.
use rustls::pki_types::{pem::PemObject as _, CertificateDer, PrivateKeyDer};
use std::sync::Arc;

const DIRECTORY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/tls/");
const CLIENT_DIRECTORY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/tls-client/");

pub fn server_config() -> Arc<rustls::ServerConfig> {
    build(rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider())).with_safe_default_protocol_versions().unwrap())
}

/// The same server, restricted to TLS 1.2.
pub(crate) fn server_config_tls12() -> Arc<rustls::ServerConfig> {
    build(rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider())).with_protocol_versions(&[&rustls::version::TLS12]).unwrap())
}

fn build(builder: rustls::ConfigBuilder<rustls::ServerConfig, rustls::WantsVerifier>) -> Arc<rustls::ServerConfig> {
    let certificate = std::fs::read(format!("{DIRECTORY}leaf.crt")).unwrap();
    let key = std::fs::read(format!("{DIRECTORY}leaf.p8")).unwrap();
    let certificates = CertificateDer::pem_slice_iter(&certificate).collect::<Result<Vec<_>, _>>().unwrap();
    let key = PrivateKeyDer::from_pem_slice(&key).unwrap();
    Arc::new(builder.with_no_client_auth().with_single_cert(certificates, key).unwrap())
}

/// The trust store holding only the test CA.
pub fn roots() -> rustls::RootCertStore {
    let authority = std::fs::read(format!("{DIRECTORY}ca.crt")).unwrap();
    let mut roots = rustls::RootCertStore::empty();
    for certificate in CertificateDer::pem_slice_iter(&authority) {
        roots.add(certificate.unwrap()).unwrap();
    }
    roots
}

/// A rustls client configuration that trusts the test CA.
pub fn client_config() -> Arc<rustls::ClientConfig> {
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots())
        .with_no_client_auth();
    Arc::new(config)
}

/// The DER of a certificate of `fixtures/tls-client`: `ca` (the CA that issued the others), `client` (CN client-user, O Engineering, usage
/// client authentication) and `nocn` (the same without a common name).
pub fn client_certificate(name: &str) -> Vec<u8> {
    let pem = std::fs::read(format!("{CLIENT_DIRECTORY}{name}.crt")).unwrap();
    CertificateDer::pem_slice_iter(&pem).next().unwrap().unwrap().as_ref().to_vec()
}

/// The DER of the server leaf certificate of the test PKI (usage server authentication only).
pub fn server_certificate() -> Vec<u8> {
    let pem = std::fs::read(format!("{DIRECTORY}leaf.crt")).unwrap();
    CertificateDer::pem_slice_iter(&pem).next().unwrap().unwrap().as_ref().to_vec()
}
