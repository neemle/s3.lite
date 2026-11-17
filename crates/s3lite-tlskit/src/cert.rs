//! Certificates and keys: the loaded form, PEM loading through `rustls-pki-types`, root stores from DER lists.
use anyhow::{anyhow, Result};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::RootCertStore;

/// A certificate chain (DER, leaf first) with its private key (PKCS#8, PKCS#1 or SEC1 DER).
#[derive(Default)]
pub struct TlsCertificate {
    pub Certificate: Vec<CertificateDer<'static>>,
    pub PrivateKey: Option<PrivateKeyDer<'static>>,
}

impl TlsCertificate {
    /// Parses a PEM certificate chain and the first PEM private key.
    pub fn from_pem(cert_pem: &[u8], key_pem: &[u8]) -> Result<TlsCertificate> {
        let chain = CertificateDer::pem_slice_iter(cert_pem)
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| anyhow!("tls: failed to parse certificate PEM data: {e}"))?;
        if chain.is_empty() {
            return Err(anyhow!("tls: failed to find any certificate PEM data in certificate input"));
        }
        let key = PrivateKeyDer::from_pem_slice(key_pem).map_err(|e| anyhow!("tls: failed to parse private key PEM data: {e}"))?;
        Ok(TlsCertificate { Certificate: chain, PrivateKey: Some(key) })
    }

    /// Reads and parses a certificate chain file and a private key file.
    pub fn from_pem_files(cert_file: &str, key_file: &str) -> Result<TlsCertificate> {
        Self::from_pem(&std::fs::read(cert_file)?, &std::fs::read(key_file)?)
    }
}

/// A root store of the parsable certificates of a DER list (unparsable entries are skipped).
pub fn root_store_from_der<'a>(ders: impl IntoIterator<Item = &'a Vec<u8>>) -> RootCertStore {
    let mut store = RootCertStore::empty();
    store.add_parsable_certificates(ders.into_iter().map(|d| CertificateDer::from(d.clone())));
    store
}
