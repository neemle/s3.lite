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
use crate::pkg::certs::load_x509_key_pair_func::LoadX509KeyPairFunc;

pub(super) struct CertificateInner<T> {
    pub(super) cert_file: String,
    pub(super) key_file: String,
    pub(super) load_cert: LoadX509KeyPairFunc<T>,
    pub(super) cert: PLRwLock<Arc<T>>,
}

impl<T> CertificateInner<T> {
pub(super) fn reload(&self) -> Result<()> {
        let certificate = (self.load_cert)(&self.cert_file, &self.key_file)?;
        *self.cert.write() = Arc::new(certificate);
        Ok(())
    }
}
