use rustls::pki_types::pem::PemObject as _;
use parking_lot::RwLock as PLRwLock;
use rustls::pki_types::CertificateDer;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use s3lite_tlskit::{ClientHelloInfo, GetCertificateFunc, GetClientCertificateFunc, TlsCertificate};
use s3lite_ctx::Ctx;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio_util::sync::CancellationToken;
use s3lite_tlskit::config::{};

// extra crates: x509-parser, rustls (all already in Cargo.toml)

// -------------------------------------------------------------------------------------------
// x509.CertPool stand-in (DER encoded certificates)
// -------------------------------------------------------------------------------------------

/// CertPool is the stand-in for Go's `*x509.CertPool`: a list of DER encoded certificates.
#[derive(Clone, Default, Debug)]
pub struct CertPool(pub Vec<Vec<u8>>);

impl std::ops::Deref for CertPool {
    type Target = Vec<Vec<u8>>;
    fn deref(&self) -> &Vec<Vec<u8>> {
        &self.0
    }
}

impl From<Vec<Vec<u8>>> for CertPool {
    fn from(certificates: Vec<Vec<u8>>) -> CertPool {
        CertPool(certificates)
    }
}

impl CertPool {
/// AddCert adds a DER encoded certificate to the pool (duplicates are ignored).
    pub fn add_cert<T: AsRef<[u8]>>(&mut self, der: T) {
        let der = der.as_ref();
        if !self.0.iter().any(|certificate| certificate.as_slice() == der) {
            self.0.push(der.to_vec());
        }
    }

/// AppendCertsFromPEM attempts to parse a series of PEM encoded certificates.
    /// It appends any certificates found to the pool and reports whether any were successfully added.
    pub fn append_certs_from_pem(&mut self, pem_certs: &[u8]) -> bool {
        let mut ok = false;
        for der in CertificateDer::pem_slice_iter(pem_certs).flatten() {
            self.add_cert(der.as_ref());
            ok = true;
        }
        ok
    }

/// Equal reports whether two pools contain the same certificates.
    pub fn equal(&self, other: &CertPool) -> bool {
        self.0.len() == other.0.len() && self.0.iter().all(|certificate| other.0.contains(certificate))
    }

/// Len returns the number of certificates in the pool.
    pub fn length(&self) -> usize {
        self.0.len()
    }

/// Converts the pool to a rustls RootCertStore (unparsable certificates are skipped).
    pub fn to_root_cert_store(&self) -> rustls::RootCertStore {
        let mut store = rustls::RootCertStore::empty();
        let ders: Vec<rustls::pki_types::CertificateDer<'static>> =
            self.0.iter().map(|certificate| rustls::pki_types::CertificateDer::from(certificate.clone())).collect();
        store.add_parsable_certificates(ders);
        store
    }
}
