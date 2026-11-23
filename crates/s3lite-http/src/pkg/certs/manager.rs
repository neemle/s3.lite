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
use crate::pkg::certs::cert_sighup::{new_certificate, spawn_reloader, verify_hostname};
use crate::pkg::certs::manager_inner::ManagerInner;

/// Manager - TLS certificate manager, serves multiple certificates (SNI) and keeps them fresh.
#[derive(Clone)]
pub struct Manager {
    pub(super) inner: Arc<ManagerInner>,
}

impl Manager {
/// AddCertificate adds a new key pair (e.g. for another domain) to the manager.
    pub fn add_certificate(&self, cert_file: &str, key_file: &str) -> Result<()> {
        let load_cert = self.inner.load_cert.clone();
        let cert = new_certificate(cert_file, key_file, move |cert_path: &str, k: &str| load_cert(cert_path, k))?;
        self.inner.certs.write().push(cert);
        Ok(())
    }

/// UpdateReloadDuration updates the interval between two automatic reloads.
    pub fn update_reload_duration(&self, duration: Duration) {
        self.inner.reload_nanos.store(duration.as_nanos() as u64, Ordering::Relaxed);
    }

/// ReloadOnSignal reloads all the certificates whenever the signal sig is received.
    pub fn reload_on_signal(&self, signal: i32) {
        let i = self.inner.clone();
        spawn_reloader(
            self.inner.ctx.clone(),
            None,
            Some(signal),
            Arc::new(move || {
                for certificate in i.certs.read().iter() {
                    let _ = certificate.reload();
                }
            }),
        );
    }

/// Reload reloads all certificates right now, returns the first error (if any).
    pub fn reload(&self) -> Result<()> {
        // every certificate is reloaded, the first failure is the answer
        let failures: Vec<Error> = self.inner.certs.read().iter().filter_map(|certificate| certificate.reload().err()).collect();
        match failures.into_iter().next() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

/// GetCertificate returns the callback to be used as `tls.Config.GetCertificate`:
    /// selects the certificate matching the SNI of the client hello, else the default one.
    pub fn get_certificate(&self) -> GetCertificateFunc {
        let manager = self.clone();
        Arc::new(move |hello: &ClientHelloInfo| manager.select_certificate(hello))
    }

pub(super) fn select_certificate(&self, hello: &ClientHelloInfo) -> Result<Arc<TlsCertificate>> {
        let certs = self.inner.certs.read();
        let def = certs.first().ok_or_else(|| anyhow!("no certificates loaded"))?;
        if certs.len() == 1 {
            return Ok(def.get_arc());
        }
        let host = if hello.server_name.is_empty() { hello.local_addr.as_str() } else { hello.server_name.as_str() };
        if !host.is_empty() {
            let matching = certs.iter().map(|certificate| certificate.get_arc()).find(|candidate| {
                candidate.certificate.first().is_some_and(|leaf| verify_hostname(leaf.as_ref(), host))
            });
            if let Some(matching) = matching {
                return Ok(matching);
            }
        }
        // no match, serve the default certificate.
        Ok(def.get_arc())
    }

/// GetClientCertificate returns the default certificate, to be used as the client
    /// certificate (`tls.Config.GetClientCertificate`).
    pub fn get_client_certificate(&self) -> Result<Arc<TlsCertificate>> {
        match self.inner.certs.read().first() {
            Some(certificate) => Ok(certificate.get_arc()),
            None => Err(anyhow!("no certificates loaded")),
        }
    }
}
