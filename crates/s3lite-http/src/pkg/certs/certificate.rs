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
use crate::pkg::certs::cert_sighup::spawn_reloader;
use crate::pkg::certs::certificate_inner::CertificateInner;

/// Certificate - is a tls.Certificate wrapper which reloads itself from the cert/key files.
pub struct Certificate<T = TlsCertificate> {
    pub(super) inner: Arc<CertificateInner<T>>,
}

impl<T> Clone for Certificate<T> {
    fn clone(&self) -> Self {
        Certificate { inner: self.inner.clone() }
    }
}

impl<T: Send + Sync + 'static> Certificate<T> {
/// Reload reloads the certificate from the files, keeping the old one on failure.
    pub fn reload(&self) -> Result<()> {
        self.inner.reload()
    }

/// Watch reloads the certificate every `interval` and on each of the given signal.
    /// It stops once ctx is done.
    pub fn watch(&self, ctx: &Ctx, interval: Duration, signal: i32) {
        let token = ctx.clone().to_token().clone();
        let inner = self.inner.clone();
        let reload: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            // errors are ignored, the previously loaded certificate stays in use
            let _ = inner.reload();
        });
        spawn_reloader(token, Some(Arc::new(move || interval)), Some(signal), reload);
    }

/// GetArc returns the current certificate.
    pub fn get_arc(&self) -> Arc<T> {
        self.inner.cert.read().clone()
    }
}

impl<T: Clone + Send + Sync + 'static> Certificate<T> {
/// Get returns a copy of the current certificate.
    pub fn get_value(&self) -> T {
        (**self.inner.cert.read()).clone()
    }
}
