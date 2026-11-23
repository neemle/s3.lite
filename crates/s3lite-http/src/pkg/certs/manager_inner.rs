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
use crate::pkg::certs::certificate::Certificate;

// -------------------------------------------------------------------------------------------
// Manager
// -------------------------------------------------------------------------------------------

// ClientHelloInfo, GetCertificateFunc, GetClientCertificateFunc: defined in s3lite-tlskit (re-exported above).

pub(super) struct ManagerInner {
    pub(super) ctx: CancellationToken,
    pub(super) load_cert: LoadX509KeyPairFunc<TlsCertificate>,
    // first one is the default certificate.
    pub(super) certs: PLRwLock<Vec<Certificate<TlsCertificate>>>,
    pub(super) reload_nanos: AtomicU64,
}
