//! Rust-only: the certificate vocabulary `crypto/tls.Config` callbacks are expressed with. These types used to live in
//! `internal::config::certs` and `pkg::certs`; they sit here so this crate has no upward reference (the manager that
//! produces them stays in `pkg::certs`).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};

/// Rust stand-in for Go's `tls.Certificate`: DER cert chain + PKCS8/PKCS1/SEC1 private key.
pub struct TlsCertificate {
    pub Certificate: Vec<CertificateDer<'static>>,
    pub PrivateKey: Option<PrivateKeyDer<'static>>,
}

impl Default for TlsCertificate {
    fn default() -> Self {
        TlsCertificate { Certificate: Vec::new(), PrivateKey: None }
    }
}

/// ClientHelloInfo - stand-in for tls.ClientHelloInfo (only what the manager needs).
#[derive(Clone, Debug, Default)]
pub struct ClientHelloInfo {
    pub ServerName: String,
    /// local address host of the connection (used when no SNI is provided).
    pub LocalAddr: String,
}

/// GetCertificateFunc - the signature of Manager.GetCertificate()'s result
/// (`func(*tls.ClientHelloInfo) (*tls.Certificate, error)`).
pub type GetCertificateFunc = Arc<dyn Fn(&ClientHelloInfo) -> Result<Arc<TlsCertificate>> + Send + Sync>;

/// GetClientCertificateFunc - `func(*tls.CertificateRequestInfo) (*tls.Certificate, error)`.
pub type GetClientCertificateFunc = Arc<dyn Fn() -> Result<Arc<TlsCertificate>> + Send + Sync>;
