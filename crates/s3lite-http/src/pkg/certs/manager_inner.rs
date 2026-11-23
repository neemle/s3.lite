use parking_lot::RwLock as PLRwLock;
use s3lite_tlskit::TlsCertificate;
use std::sync::atomic::AtomicU64;
use tokio_util::sync::CancellationToken;
use crate::pkg::certs::LoadX509KeyPairFunc;
use crate::pkg::certs::Certificate;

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
